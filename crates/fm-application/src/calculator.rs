//! The calculator behind `=` in the command palette (task 0570): arithmetic and unit conversions
//! by `fend-core`, offline. No exchange rates or random numbers are configured, and every
//! evaluation is bounded in input, time and output.

use std::time::{Duration, Instant};

use tokio::sync::Semaphore;

use crate::ApplicationError;

const MAX_EXPRESSION_CHARS: usize = 300;
const MAX_RESULT_CHARS: usize = 1_000;
const DEADLINE: Duration = Duration::from_secs(1);
/// How long a request waits; some work inside `fend-core` never looks at the deadline.
const ANSWER_WITHIN: Duration = Duration::from_secs(2);
/// Evaluations running at once, runaway ones included.
static RUNNING: Semaphore = Semaphore::const_new(2);
/// Syntax that is refused: functions and variables (a function can call itself until the
/// process dies), and dates and shifts (`fend-core` loops over those without looking at the
/// deadline).
const REFUSED: [&str; 8] = [":", "\\", "\u{3bb}", "=", ";", "@", "<<", ">>"];
/// The parser recurses once per nesting level.
const STACK_BYTES: usize = 16 * 1024 * 1024;

struct Deadline(Instant);

impl fend_core::Interrupt for Deadline {
    fn should_interrupt(&self) -> bool {
        Instant::now() >= self.0
    }
}

fn invalid(message: impl Into<String>) -> ApplicationError {
    ApplicationError::InvalidRequest(message.into())
}

fn evaluate_now(expression: &str) -> Result<String, ApplicationError> {
    let mut context = fend_core::Context::new();
    let result = fend_core::evaluate_with_interrupt(
        expression,
        &mut context,
        &Deadline(Instant::now() + DEADLINE),
    )
    .map_err(invalid)?;
    let text = result.get_main_result();
    if text.chars().count() > MAX_RESULT_CHARS {
        return Err(invalid("the result is too long to show"));
    }
    Ok(text.to_owned())
}

/// The value of `expression`.
pub(crate) async fn evaluate(expression: String) -> Result<String, ApplicationError> {
    if expression.chars().count() > MAX_EXPRESSION_CHARS {
        return Err(invalid("the expression is too long"));
    }
    if REFUSED.iter().any(|syntax| expression.contains(syntax)) {
        return Err(invalid(
            "only numbers, units and functions can be calculated here",
        ));
    }
    let permit = RUNNING
        .try_acquire()
        .map_err(|_| invalid("still busy with an earlier expression"))?;
    let (answer, receiver) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("calculator".into())
        .stack_size(STACK_BYTES)
        .spawn(move || {
            let _permit = permit;
            // Nobody listens any more when the request was dropped.
            let _ = answer.send(evaluate_now(&expression));
        })
        .map_err(|error| invalid(error.to_string()))?;
    tokio::time::timeout(ANSWER_WITHIN, receiver)
        .await
        .map_err(|_| invalid("the expression takes too long"))?
        .map_err(|_| invalid("the expression cannot be evaluated"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn answer(expression: &str) -> Result<String, ApplicationError> {
        evaluate(expression.to_owned()).await
    }

    /// Evaluations share a small number of threads, so these tests take turns.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn refuses_syntax_that_can_kill_or_hang_the_process() {
        let _turn = TURN.lock().await;
        for expression in [
            "(x: x x)(x: x x)",
            "(\\x. x x)(\\x. x x)",
            "a = 1; a",
            "1<<100000000000",
            "@2020-01-01 + 1000000000000 days",
        ] {
            assert!(answer(expression).await.is_err(), "{expression}");
        }
    }

    #[tokio::test]
    async fn calculates_and_converts_units() {
        let _turn = TURN.lock().await;
        assert_eq!(answer("2 + 3 * 4").await.unwrap(), "14");
        assert_eq!(answer("1 GiB to MB").await.unwrap(), "1073.741824 MB");
        assert!(answer("5 km to miles").await.unwrap().ends_with("miles"));
    }

    #[tokio::test]
    async fn knows_no_exchange_rates() {
        let _turn = TURN.lock().await;
        assert!(answer("100 EUR to USD").await.is_err());
    }

    #[tokio::test]
    async fn says_what_is_wrong() {
        let _turn = TURN.lock().await;
        let error = answer("1 kg to m").await.unwrap_err();
        assert!(matches!(error, ApplicationError::InvalidRequest(message) if !message.is_empty()));
    }

    #[tokio::test]
    async fn gives_up_on_input_that_asks_for_too_much() {
        let _turn = TURN.lock().await;
        let started = Instant::now();
        for expression in [
            "9^9^9^9".to_owned(),
            "2^1000000000".to_owned(),
            "1e1000000000".to_owned(),
            "today + 1000000000000 days".to_owned(),
            "1000000000 choose 500000000".to_owned(),
            "100000!".to_owned(),
            "1".repeat(MAX_EXPRESSION_CHARS + 1),
            format!("{}1", "(".repeat(MAX_EXPRESSION_CHARS - 1)),
        ] {
            let result = answer(&expression).await;
            assert!(
                result
                    .as_ref()
                    .map_or(true, |text| text.len() <= MAX_RESULT_CHARS),
                "{expression}"
            );
        }
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
