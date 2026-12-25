//! What happens between the person and a turn that is running: what they type reaches the model at
//! its next step, and they are told what is being waited for.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sendril_agent::Message;

use crate::input::SharedLines;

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
    /// Commands typed meanwhile, for the prompt.
    commands: Vec<String>,
    calls: BTreeMap<u64, Call>,
    /// When a reply was last arriving.
    heard: Option<Instant>,
    /// Stopping and steering have been explained.
    hinted: bool,
    last_call: u64,
}

#[derive(Debug)]
struct Call {
    model: String,
    since: Instant,
    queued: bool,
    member: Option<String>,
    /// Characters of the reply that have arrived.
    written: usize,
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
        }
    }
}

impl Busy {
    /// More of the reply has arrived.
    pub fn arrived(&self, characters: usize) {
        if let Some(call) = self.live.state().calls.get_mut(&self.call) {
            call.written += characters;
        }
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.live.state().calls.remove(&self.call);
    }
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

    /// The notes from number `from` on.
    pub fn since(&self, from: usize) -> Vec<String> {
        self.state().notes.get(from..).unwrap_or_default().to_vec()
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
        all.insert(place, Message::User(said(note)));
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

    #[test]
    fn a_note_stays_where_it_arrived() {
        let mut heard = Vec::new();
        let mut messages = vec![Message::User("job".into())];
        let first = with_notes(&messages, &mut heard, vec!["n".into()]);
        assert_eq!(
            first,
            [Message::User("job".into()), Message::User(said("n"))]
        );
        messages.push(Message::Note("later".into()));
        let next = with_notes(&messages, &mut heard, Vec::new());
        assert_eq!(next[1], Message::User(said("n")));
        assert_eq!(next[2], Message::Note("later".into()));
    }
}
