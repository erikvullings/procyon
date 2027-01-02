//! Sub-agents a chat leaves working while the person goes on: which are running, what they
//! finished with, and the approvals they wait for. A question is never asked while the person is
//! typing: it waits until they press Enter, or is asked at once while a turn runs.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use sendril_agent::ToolOutput;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::approval::{Approver, Question};
use crate::shown::visible;
use crate::stop::Stop;

/// How long a stopped task has to end by itself before it is dropped.
const STOP_GRACE: Duration = Duration::from_secs(2);

/// Says something to a person who is typing, without disturbing the line.
pub type Printer = Box<dyn FnMut(String) + Send>;

/// An approval a task waits for.
pub struct Ask {
    /// The question, naming the task.
    pub question: Question,
    reply: oneshot::Sender<bool>,
}

struct Running {
    id: usize,
    title: String,
    stop: Stop,
    waiting: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

/// What a task finished with.
#[derive(Debug, Clone)]
pub struct Finished {
    /// The task's number.
    pub id: usize,
    /// What it was.
    pub title: String,
    /// Its report and the files it changed.
    pub output: ToolOutput,
}

impl Finished {
    /// What the coordinator is told.
    pub fn message(&self) -> String {
        format!(
            "[Background task {} ({}) finished; this is its report, not a message of the \
             person.]\n{}",
            self.id, self.title, self.output.text
        )
    }
}

/// The background tasks of one chat.
pub struct Background {
    next: AtomicUsize,
    running: Mutex<Vec<Running>>,
    finished: Mutex<Vec<Finished>>,
    asks: mpsc::UnboundedSender<Ask>,
    asked: tokio::sync::Mutex<mpsc::UnboundedReceiver<Ask>>,
    printer: Mutex<Option<Printer>>,
}

impl Default for Background {
    fn default() -> Self {
        let (asks, asked) = mpsc::unbounded_channel();
        Self {
            next: AtomicUsize::new(0),
            running: Mutex::default(),
            finished: Mutex::default(),
            asks,
            asked: tokio::sync::Mutex::new(asked),
            printer: Mutex::default(),
        }
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Background {
    /// Where notices go while the person types; `None` while they do not.
    pub fn at_prompt(&self, printer: Option<Printer>) {
        *locked(&self.printer) = printer;
    }

    fn notify(&self, text: &str) {
        let text = visible(text);
        match locked(&self.printer).as_mut() {
            Some(print) => print(format!("· {text}\n")),
            None => eprintln!("· {text}"),
        }
    }

    /// Starts `work` as a task called `title`. It gets the signal that stops it and, from
    /// `approver`, one whose questions are queued for the person.
    pub fn spawn<F, Work>(
        self: &Arc<Self>,
        title: &str,
        approver: Arc<dyn Approver>,
        work: F,
    ) -> usize
    where
        F: FnOnce(Stop, Arc<dyn Approver>) -> Work + Send + 'static,
        Work: Future<Output = ToolOutput> + Send + 'static,
    {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let stop = Stop::default();
        let waiting = Arc::new(AtomicBool::new(false));
        // A person is asked through the queue; an automatic answer needs none.
        let approver = if approver.interactive() {
            Arc::new(Queued {
                board: Arc::clone(self),
                id,
                waiting: Arc::clone(&waiting),
            }) as Arc<dyn Approver>
        } else {
            approver
        };
        locked(&self.running).push(Running {
            id,
            title: title.to_owned(),
            stop: stop.clone(),
            waiting,
            handle: None,
        });
        let (board, title) = (Arc::clone(self), title.to_owned());
        let handle = tokio::spawn(async move {
            let token = stop.token();
            let work = work(stop, approver);
            let output = tokio::select! {
                output = work => output,
                () = async {
                    token.cancelled().await;
                    tokio::time::sleep(STOP_GRACE).await;
                } => ToolOutput::error(title.clone(), "it was stopped."),
            };
            locked(&board.running).retain(|task| task.id != id);
            // A stopped task has nothing to say to the coordinator.
            if !token.is_cancelled() {
                board.notify(&format!(
                    "task {id} ({title}) finished; its report goes with your next message"
                ));
                locked(&board.finished).push(Finished { id, title, output });
            }
        });
        if let Some(task) = locked(&self.running).iter_mut().find(|task| task.id == id) {
            task.handle = Some(handle);
        }
        id
    }

    /// One line per running task.
    pub fn list(&self) -> Vec<String> {
        locked(&self.running)
            .iter()
            .map(|task| {
                let state = if task.waiting.load(Ordering::SeqCst) {
                    "waits for your approval"
                } else {
                    "running"
                };
                format!("{}  {state}  {}", task.id, task.title)
            })
            .collect()
    }

    /// Stops the task `id`; `false` when none runs under that number.
    pub fn stop(&self, id: usize) -> bool {
        let running = locked(&self.running);
        let found = running.iter().find(|task| task.id == id);
        if let Some(task) = found {
            task.stop.stop();
        }
        found.is_some()
    }

    /// Stops every task and waits for them to end.
    pub async fn stop_all(&self) {
        let handles: Vec<JoinHandle<()>> = locked(&self.running)
            .iter_mut()
            .filter_map(|task| {
                task.stop.stop();
                task.handle.take()
            })
            .collect();
        for handle in handles {
            // Each ends within its grace; a panic has nothing left to stop.
            let _ = handle.await;
        }
        locked(&self.running).clear();
    }

    /// The reports of the tasks that finished since the last call.
    pub fn take_finished(&self) -> Vec<Finished> {
        std::mem::take(&mut *locked(&self.finished))
    }

    /// The reports not yet taken, which stay to be taken.
    pub fn undelivered(&self) -> Vec<Finished> {
        locked(&self.finished).clone()
    }

    /// The next approval a task waits for, waiting for one.
    pub async fn question(&self) -> Ask {
        let mut asked = self.asked.lock().await;
        loop {
            if let Some(ask) = asked.recv().await
                && !ask.reply.is_closed()
            {
                return ask;
            }
        }
    }

    /// An approval already queued.
    pub async fn queued_question(&self) -> Option<Ask> {
        let mut asked = self.asked.lock().await;
        while let Ok(ask) = asked.try_recv() {
            if !ask.reply.is_closed() {
                return Some(ask);
            }
        }
        None
    }

    /// Puts `ask` to the person through `approver`.
    pub async fn answer(ask: Ask, approver: &dyn Approver) {
        let allowed = approver.ask(&ask.question).await;
        // A task stopped meanwhile waits no longer.
        let _ = ask.reply.send(allowed);
    }
}

/// The approver of a background task.
struct Queued {
    board: Arc<Background>,
    id: usize,
    waiting: Arc<AtomicBool>,
}

#[async_trait]
impl Approver for Queued {
    async fn ask(&self, question: &Question) -> bool {
        let mut question = question.clone();
        question.title = format!("task {}: {}", self.id, question.title);
        let (reply, answer) = oneshot::channel();
        self.waiting.store(true, Ordering::SeqCst);
        let sent = self.board.asks.send(Ask { question, reply });
        self.board.notify(&format!(
            "task {} asks for approval; press Enter to answer",
            self.id
        ));
        let allowed = sent.is_ok() && answer.await.unwrap_or(false);
        self.waiting.store(false, Ordering::SeqCst);
        allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval::{AutoApprove, QuestionKind};

    struct Person;

    #[async_trait]
    impl Approver for Person {
        async fn ask(&self, _: &Question) -> bool {
            true
        }
        fn interactive(&self) -> bool {
            true
        }
    }

    fn question() -> Question {
        Question {
            kind: QuestionKind::Edit,
            title: "Edit a".to_owned(),
            body: String::new(),
            danger: None,
        }
    }

    fn done(text: &str) -> ToolOutput {
        ToolOutput::new("step", text)
    }

    #[tokio::test]
    async fn a_task_waits_for_its_approval_and_its_report_is_taken_once() {
        let board = Arc::new(Background::default());
        board.spawn("fix", Arc::new(Person), |_, approver| async move {
            let allowed = approver.ask(&question()).await;
            done(if allowed { "allowed" } else { "declined" })
        });
        let ask = board.question().await;
        assert_eq!(ask.question.title, "task 1: Edit a");
        assert_eq!(board.list(), ["1  waits for your approval  fix"]);
        Background::answer(ask, &Person).await;
        while !board.list().is_empty() {
            tokio::task::yield_now().await;
        }
        let finished = board.take_finished();
        assert_eq!(finished[0].output.text, "allowed");
        assert!(board.take_finished().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn one_task_is_stopped_without_the_others_and_leaving_stops_all() {
        let board = Arc::new(Background::default());
        for title in ["one", "two"] {
            board.spawn(title, Arc::new(AutoApprove), |_, _| std::future::pending());
        }
        assert!(board.stop(1));
        assert!(!board.stop(7));
        tokio::time::sleep(STOP_GRACE * 2).await;
        assert_eq!(board.list(), ["2  running  two"]);
        board.stop_all().await;
        assert!(board.list().is_empty());
        assert!(board.take_finished().is_empty());
    }
}
