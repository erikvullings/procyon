//! What happens between the person and a turn that is running: what they type reaches the model at
//! its next step, and they are told what is being waited for.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sendril_agent::Message;

use crate::input::SharedLines;
use crate::timing::{self, Turn};

/// A call this young is not worth a line yet, and the lines are this far apart.
const QUIET: Duration = Duration::from_secs(15);
const EVERY: Duration = Duration::from_secs(30);
/// How long one look for typed input lasts.
const LOOK: Duration = Duration::from_millis(200);
/// How long the input is left free between looks. A lock is not handed over in turn: without this a
/// question waiting for it may never get it.
const GAP: Duration = Duration::from_millis(10);

tokio::task_local! {
    /// The team member whose calls these are.
    static MEMBER: String;
}

/// Runs `work` with its model calls reported as `member`'s.
pub async fn as_member<F: Future>(member: String, work: F) -> F::Output {
    MEMBER.scope(member, work).await
}

/// What the person typed while a turn ran, and the model calls now open.
#[derive(Debug, Default)]
pub struct Live {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Every note so far: members read on from where they started.
    notes: Vec<String>,
    /// How many of them the lead has.
    read: usize,
    /// How many of them members have been given.
    given: usize,
    /// Commands typed meanwhile, for the prompt.
    commands: Vec<String>,
    calls: BTreeMap<u64, Call>,
    /// When a reply was last arriving.
    heard: Option<Instant>,
    /// Stopping and steering have been explained.
    hinted: bool,
    /// Times and speeds are not shown.
    untimed: bool,
    /// What each has spent since the turn began, and when that was.
    turn: Turn,
    began: Option<Instant>,
    /// Member jobs running, since when any did, and for how long some did before.
    jobs: usize,
    delegating: Option<Instant>,
    delegated: Duration,
    last_call: u64,
}

#[derive(Debug)]
struct Call {
    model: String,
    since: Instant,
    queued: bool,
    member: Option<String>,
    /// Characters of the reply that have arrived, and when the first did.
    written: usize,
    first: Option<Instant>,
    sent: Option<Instant>,
}

/// One open model call, until dropped.
#[derive(Debug)]
pub struct Busy {
    live: Arc<Live>,
    call: u64,
}

impl Busy {
    /// The call has room on its machine and is on its way.
    pub fn sent(&self) {
        if let Some(call) = self.live.state().calls.get_mut(&self.call) {
            call.queued = false;
            call.sent = Some(Instant::now());
        }
    }
}

impl Busy {
    /// More of the reply has arrived.
    pub fn arrived(&self, characters: usize) {
        if let Some(call) = self.live.state().calls.get_mut(&self.call) {
            call.written += characters;
            call.first.get_or_insert_with(Instant::now);
        }
    }

    /// The tokens the server counted for this call.
    pub fn used(&self, input: u64, cached: u64, output: u64) {
        let mut state = self.live.state();
        let Some(member) = state.calls.get(&self.call).map(|call| call.member.clone()) else {
            return;
        };
        let times = state.turn.entry(member).or_default();
        times.input += input;
        times.cached += cached;
        times.output += output;
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let mut state = self.live.state();
        let Some(call) = state.calls.remove(&self.call) else {
            return;
        };
        let now = Instant::now();
        let times = state.turn.entry(call.member).or_default();
        times.model = call.model;
        times.queued += call
            .sent
            .unwrap_or(now)
            .saturating_duration_since(call.since);
        if let Some(sent) = call.sent {
            times.calls += 1;
            times.generating += now.saturating_duration_since(sent);
        }
        if let Some(first) = call.first {
            times.replying += now.saturating_duration_since(first);
        }
    }
}

/// One member's job, until dropped.
#[derive(Debug)]
pub struct Working {
    live: Arc<Live>,
    member: String,
    since: Instant,
}

impl Drop for Working {
    fn drop(&mut self) {
        let mut state = self.live.state();
        let member = Some(std::mem::take(&mut self.member));
        state.turn.entry(member).or_default().jobs += self.since.elapsed();
        state.jobs = state.jobs.saturating_sub(1);
        if state.jobs == 0
            && let Some(since) = state.delegating.take()
        {
            state.delegated += since.elapsed();
        }
    }
}

/// Tokens a second, guessed from what has arrived: about four characters are one.
fn speed(call: &Call, now: Instant) -> Option<usize> {
    let millis = now.saturating_duration_since(call.first?).as_millis();
    let millis = usize::try_from(millis)
        .ok()
        .filter(|millis| *millis >= 1000)?;
    Some(call.written * 250 / millis)
}

impl Live {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a typed line; says whether the model gets it (a `/command` waits for the prompt).
    pub fn typed(&self, line: &str) -> bool {
        let line = line.trim();
        if line.is_empty() {
            return false;
        }
        let command = line.starts_with('/');
        let mut state = self.state();
        if command {
            state.commands.push(line.to_owned());
        } else {
            state.notes.push(line.to_owned());
        }
        !command
    }

    /// The notes the lead has not had.
    pub fn for_lead(&self) -> Vec<String> {
        let mut state = self.state();
        let new = state.notes.get(state.read..).unwrap_or_default().to_vec();
        state.read = state.notes.len();
        new
    }

    /// How many notes there have been.
    pub fn count(&self) -> usize {
        self.state().notes.len()
    }

    /// The notes from number `from` on, for a member.
    pub fn since(&self, from: usize) -> Vec<String> {
        let mut state = self.state();
        state.given = state.notes.len();
        state.notes.get(from..).unwrap_or_default().to_vec()
    }

    /// The notes members were given and the lead was not, which count as read from now on: the
    /// turn was theirs.
    pub fn taken_by_members(&self) -> Vec<String> {
        let mut state = self.state();
        let (read, given) = (state.read, state.given.max(state.read));
        state.read = given;
        state.notes[read..given].to_vec()
    }

    /// What no turn took: the next command, else the notes the lead never got.
    pub fn left_over(&self) -> Option<String> {
        let command = {
            let mut state = self.state();
            (!state.commands.is_empty()).then(|| state.commands.remove(0))
        };
        command.or_else(|| {
            let notes = self.for_lead();
            (!notes.is_empty()).then(|| notes.join("\n"))
        })
    }

    /// A reply is arriving, so there is something to watch.
    pub fn heard(&self) {
        self.state().heard = Some(Instant::now());
    }

    /// Whether times and speeds are shown.
    pub fn timed(&self, timed: bool) {
        self.state().untimed = !timed;
    }

    /// Records a job of `member`.
    pub fn job(self: &Arc<Self>, member: &str) -> Working {
        let mut state = self.state();
        state.jobs += 1;
        state.delegating.get_or_insert_with(Instant::now);
        drop(state);
        Working {
            live: Arc::clone(self),
            member: member.to_owned(),
            since: Instant::now(),
        }
    }

    /// Starts counting anew.
    pub fn begin_turn(&self) {
        let mut state = self.state();
        state.turn.clear();
        state.delegated = Duration::ZERO;
        let now = Instant::now();
        state.began = Some(now);
        // A job left working in the background counts from here on.
        if let Some(since) = &mut state.delegating {
            *since = now;
        }
    }

    /// Where the turn went; nothing when it asked no model or times are off.
    pub fn end_turn(&self) -> Vec<String> {
        let mut state = self.state();
        let Some(began) = state.began.take() else {
            return Vec::new();
        };
        if state.untimed || state.turn.values().all(|times| times.calls == 0) {
            return Vec::new();
        }
        let delegated = state.delegated
            + state
                .delegating
                .map_or(Duration::ZERO, |since| since.elapsed());
        timing::summary(&state.turn, began.elapsed(), delegated)
    }

    /// One line on what is at work now: how long the turn has run, and each open call's speed.
    pub fn status(&self, now: Instant) -> Option<String> {
        let state = self.state();
        if state.untimed {
            return None;
        }
        let mut parts = vec![timing::span(now.saturating_duration_since(state.began?))];
        parts.extend(state.calls.values().map(|call| {
            let who = call.member.as_deref().unwrap_or("lead");
            match speed(call, now) {
                _ if call.queued => format!("{who} queued"),
                Some(speed) => format!("{who} ~{speed} tok/s"),
                None => format!("{who} reading"),
            }
        }));
        Some(parts.join(" · "))
    }

    /// Records a call of `model`, waiting for room until [`Busy::sent`].
    pub fn calls(self: &Arc<Self>, model: &str) -> Busy {
        let mut state = self.state();
        state.last_call += 1;
        let call = state.last_call;
        state.calls.insert(
            call,
            Call {
                model: model.to_owned(),
                since: Instant::now(),
                queued: true,
                member: MEMBER.try_with(Clone::clone).ok(),
                written: 0,
                first: None,
                sent: None,
            },
        );
        drop(state);
        Busy {
            live: Arc::clone(self),
            call,
        }
    }

    /// What is being waited for at `now`, once it has taken a while.
    pub fn waiting(&self, now: Instant) -> Option<String> {
        let mut state = self.state();
        let age = |call: &Call| now.saturating_duration_since(call.since);
        let arriving = state
            .heard
            .is_some_and(|heard| now.saturating_duration_since(heard) < QUIET);
        if arriving || !state.calls.values().any(|call| age(call) >= QUIET) {
            return None;
        }
        let timed = !state.untimed;
        let calls: Vec<String> = state
            .calls
            .values()
            .map(|call| {
                let seconds = age(call).as_secs();
                let member = call
                    .member
                    .as_ref()
                    .map_or_else(String::new, |member| format!("{member} on "));
                let progress = match call.written {
                    _ if call.queued => ", in the queue".to_owned(),
                    0 => String::new(),
                    few @ ..1000 => format!(", {few} characters so far"),
                    many => format!(", {}.{}k characters so far", many / 1000, many % 1000 / 100),
                };
                let progress = match speed(call, now).filter(|_| timed) {
                    Some(speed) => format!("{progress}, ~{speed} tok/s"),
                    None => progress,
                };
                format!(
                    "{member}{} {}:{:02}{progress}",
                    call.model,
                    seconds / 60,
                    seconds % 60
                )
            })
            .collect();
        let hint = if std::mem::replace(&mut state.hinted, true) {
            ""
        } else {
            " (type a note, or Ctrl-C to stop)"
        };
        Some(format!("still waiting for {}{hint}", calls.join("; ")))
    }
}

/// `messages` with the person's notes where they arrived: `heard` holds how long the
/// conversation was then, and `new` arrived now.
pub fn with_notes(
    messages: &[Message],
    heard: &mut Vec<(usize, String)>,
    new: Vec<String>,
) -> Vec<Message> {
    heard.extend(new.into_iter().map(|note| (messages.len(), note)));
    let mut all = messages.to_vec();
    for (inserted, (at, note)) in heard.iter().enumerate() {
        let place = (at + inserted).min(all.len());
        all.insert(place, Message::Note(said(note)));
    }
    all
}

/// A note as a model reads it.
pub fn said(note: &str) -> String {
    format!("The person added while you work: {note}\nTake it into account from here on.")
}

/// Reads what is typed and reports the waiting, on a thread, until dropped.
#[derive(Debug)]
pub struct Listening {
    done: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Listening {
    /// Listens while nobody else reads `lines`: an approval question holds them.
    pub fn start(lines: SharedLines, live: Arc<Live>) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&done);
        let thread = std::thread::spawn(move || listen(&lines, &live, &stop));
        Self {
            done,
            thread: Some(thread),
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        crate::notebar::lower();
    }
}

fn listen(lines: &SharedLines, live: &Live, done: &AtomicBool) {
    let mut told = Instant::now();
    let mut over = false;
    while !done.load(Ordering::SeqCst) {
        std::thread::sleep(GAP);
        let Ok(_free) = lines.try_lock() else {
            std::thread::sleep(LOOK);
            continue;
        };
        // Raised only while the lines are held: a question takes them, and the terminal back.
        #[cfg(unix)]
        let pinned = !over && crate::notebar::raise();
        #[cfg(not(unix))]
        let pinned = false;
        match (!over).then(|| typed_within(LOOK)).flatten() {
            Some(Some(bytes)) => {
                #[cfg(unix)]
                let lines = if pinned {
                    crate::notebar::keys(&bytes)
                } else {
                    String::from_utf8_lossy(&bytes)
                        .lines()
                        .map(str::to_owned)
                        .collect()
                };
                #[cfg(not(unix))]
                let lines: Vec<String> = Vec::new();
                for line in lines {
                    if live.typed(&line) {
                        eprintln!(
                            "· noted, the model gets it at its next step: {}",
                            line.trim()
                        );
                    } else if !line.trim().is_empty() {
                        eprintln!("· after this turn: {}", line.trim());
                    }
                }
            }
            Some(None) => {
                over = true;
                crate::notebar::lower();
            }
            None => {
                if over {
                    std::thread::sleep(LOOK);
                }
                #[cfg(unix)]
                if pinned {
                    crate::notebar::status(live.status(Instant::now()).unwrap_or_default());
                }
                if told.elapsed() >= EVERY
                    && let Some(waiting) = live.waiting(Instant::now())
                {
                    eprintln!("· {waiting}");
                    told = Instant::now();
                }
            }
        }
    }
}

/// What was typed, if anything was within `wait`; `Some(None)` once the input is over.
#[cfg(unix)]
fn typed_within(wait: Duration) -> Option<Option<Vec<u8>>> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    let stdin = rustix::stdio::stdin();
    let timeout = Timespec::try_from(wait).ok()?;
    let mut watched = [PollFd::new(&stdin, PollFlags::IN)];
    if poll(&mut watched, Some(&timeout)).ok()? == 0 {
        return None;
    }
    // Nothing is left in a buffer of ours: what is not read now is still there to poll.
    let mut buffer = [0_u8; 4096];
    match rustix::io::read(stdin, &mut buffer) {
        Ok(0) | Err(_) => Some(None),
        Ok(read) => Some(Some(buffer[..read].to_vec())),
    }
}

/// Elsewhere the input cannot be looked at without blocking: notes are not taken.
#[cfg(not(unix))]
fn typed_within(wait: Duration) -> Option<Option<Vec<u8>>> {
    std::thread::sleep(wait);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_a_member_took_starts_no_turn_of_the_lead() {
        let live = Live::default();
        live.typed("use tabs");
        assert_eq!(live.since(0), ["use tabs"]);
        live.typed("too late");
        assert_eq!(live.taken_by_members(), ["use tabs"]);
        assert_eq!(live.left_over().as_deref(), Some("too late"));
    }

    #[test]
    fn a_note_reaches_the_lead_once_and_a_command_waits_for_the_prompt() {
        let live = Live::default();
        assert!(!live.typed("   "));
        assert!(live.typed("use one executor"));
        assert!(!live.typed("/tasks"));
        assert_eq!(live.for_lead(), ["use one executor"]);
        assert!(live.for_lead().is_empty());
        assert_eq!(live.since(0), ["use one executor"]);
        assert!(live.typed("and test it"));
        assert_eq!(live.left_over(), Some("/tasks".to_owned()));
        assert_eq!(live.left_over(), Some("and test it".to_owned()));
        assert_eq!(live.left_over(), None);
    }

    #[test]
    fn a_call_is_reported_once_it_takes_a_while_and_not_after_it_ends() {
        let live = Arc::new(Live::default());
        let call = live.calls("muse");
        let now = Instant::now();
        assert_eq!(live.waiting(now), None);
        let later = now + Duration::from_secs(75);
        let queued = live.waiting(later).expect("waiting");
        assert!(
            queued.contains("muse 1:1") && queued.contains("queue"),
            "{queued}"
        );
        call.sent();
        live.heard();
        assert_eq!(live.waiting(Instant::now()), None);
        assert!(!live.waiting(later).expect("waiting").contains("queue"));
        drop(call);
        assert_eq!(live.waiting(later), None);
    }

    #[tokio::test]
    async fn a_members_call_is_named_shows_what_arrived_and_the_hint_comes_once() {
        let live = Arc::new(Live::default());
        let call = as_member("executor".to_owned(), async { live.calls("nano") }).await;
        call.sent();
        call.arrived(3000);
        call.arrived(200);
        let later = Instant::now() + Duration::from_secs(75);
        let first = live.waiting(later).expect("waiting");
        assert!(first.contains("executor on nano 1:1"), "{first}");
        assert!(first.contains("3.2k characters so far"), "{first}");
        assert!(first.contains("Ctrl-C"), "{first}");
        let second = live.waiting(later).expect("waiting");
        assert!(!second.contains("Ctrl-C"), "{second}");
    }

    #[tokio::test]
    async fn a_turn_counts_each_members_calls_and_tokens_and_can_be_left_untold() {
        let live = Arc::new(Live::default());
        live.begin_turn();
        let job = live.job("executor");
        let call = as_member("executor".to_owned(), async { live.calls("nano") }).await;
        call.sent();
        call.arrived(400);
        call.used(1000, 0, 100);
        let status = live
            .status(Instant::now() + Duration::from_secs(2))
            .expect("status");
        assert!(status.contains("executor ~"), "{status}");
        drop((call, job));
        let lines = live.end_turn();
        assert!(lines[0].starts_with("Turn took "), "{lines:?}");
        assert!(lines[1].contains("executor (nano)"), "{lines:?}");
        assert!(lines[1].contains("1 call, 1.0k in, 100 out"), "{lines:?}");

        live.timed(false);
        live.begin_turn();
        drop(live.calls("muse"));
        assert_eq!(live.status(Instant::now()), None);
        assert!(live.end_turn().is_empty());
    }

    #[test]
    fn a_note_stays_where_it_arrived() {
        let mut heard = Vec::new();
        let mut messages = vec![Message::User("job".into())];
        let first = with_notes(&messages, &mut heard, vec!["n".into()]);
        assert_eq!(
            first,
            [Message::User("job".into()), Message::Note(said("n"))]
        );
        messages.push(Message::Note("later".into()));
        let next = with_notes(&messages, &mut heard, Vec::new());
        assert_eq!(next[1], Message::Note(said("n")));
        assert_eq!(next[2], Message::Note("later".into()));
    }

    #[test]
    fn a_job_from_an_earlier_turn_counts_from_the_start_of_this_one() {
        let live = Arc::new(Live::default());
        let job = live.job("executor");
        let before = Instant::now();
        live.begin_turn();
        assert!(live.state().delegating.is_some_and(|since| since >= before));
        drop(job);
    }
}
