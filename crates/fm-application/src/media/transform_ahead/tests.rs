use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::*;

/// How many computations run at once, and the most that ever did.
#[derive(Default)]
struct Gauge {
    running: AtomicUsize,
    most: AtomicUsize,
    computed: AtomicUsize,
}

fn ahead(cpus: usize, window: usize, budget: u32) -> (Arc<Gauge>, TransformAhead<usize, usize>) {
    let gauge = Arc::new(Gauge::default());
    let seen = Arc::clone(&gauge);
    let pipeline = TransformAhead::with_cpu(
        Arc::new(Semaphore::new(cpus)),
        window,
        budget,
        move |input: usize, _: &CancellationToken| {
            let now = seen.running.fetch_add(1, Ordering::SeqCst) + 1;
            seen.most.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(30));
            seen.running.fetch_sub(1, Ordering::SeqCst);
            seen.computed.fetch_add(1, Ordering::SeqCst);
            input * 10
        },
    );
    (gauge, pipeline)
}

async fn drain(
    pipeline: &TransformAhead<usize, usize>,
    count: usize,
    mebibytes: impl Fn(usize) -> u64,
) -> Vec<usize> {
    let token = CancellationToken::new();
    let mut results = Vec::new();
    for index in 0..count {
        let load = |at| {
            let mebibytes = mebibytes(at);
            async move {
                Ok(Some(Loaded {
                    input: at,
                    mebibytes,
                }))
            }
        };
        let computed = pipeline
            .result(index, count, load, &token)
            .await
            .expect("result")
            .expect("some");
        results.push(computed.value);
    }
    results
}

#[tokio::test(flavor = "multi_thread")]
async fn computes_in_parallel_within_the_cpu_budget_and_answers_in_order() {
    let (gauge, pipeline) = ahead(3, 5, 1_000);

    let results = drain(&pipeline, 12, |_| 1).await;

    assert_eq!(results, (0..12).map(|at| at * 10).collect::<Vec<_>>());
    let most = gauge.most.load(Ordering::SeqCst);
    assert!((2..=3).contains(&most), "{most}");
    assert_eq!(gauge.computed.load(Ordering::SeqCst), 12);
}

#[tokio::test(flavor = "multi_thread")]
async fn large_items_wait_for_memory_and_an_oversize_one_runs_alone() {
    let (gauge, pipeline) = ahead(8, 6, 100);
    let results = drain(&pipeline, 6, |at| if at == 2 { 5_000 } else { 60 }).await;

    assert_eq!(results.len(), 6);
    assert_eq!(gauge.most.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn items_without_work_and_asking_again_are_answered() {
    let (gauge, pipeline) = ahead(2, 4, 100);
    let token = CancellationToken::new();
    let load = |at: usize| async move {
        Ok((at != 1).then_some(Loaded {
            input: at,
            mebibytes: 1,
        }))
    };
    for (index, expected) in [(0, Some(0)), (1, None), (2, Some(20)), (0, Some(0))] {
        let computed = pipeline
            .result(index, 3, load, &token)
            .await
            .expect("result");
        assert_eq!(computed.map(|computed| computed.value), expected, "{index}");
    }
    // Item 0 was asked for twice, and nothing ahead of it was started again.
    assert_eq!(gauge.computed.load(Ordering::SeqCst), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failure_ahead_is_reported_on_its_turn() {
    let (_, pipeline) = ahead(2, 4, 100);
    let token = CancellationToken::new();
    let load = |at: usize| async move {
        if at == 1 {
            return Err(ExecutionError::Failed("unreadable".into()));
        }
        Ok(Some(Loaded {
            input: at,
            mebibytes: 1,
        }))
    };

    assert!(pipeline.result(0, 3, load, &token).await.is_ok());
    assert!(pipeline.result(1, 3, load, &token).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_stops_starting_work() {
    let (gauge, pipeline) = ahead(1, 8, 100);
    let token = CancellationToken::new();
    let load = |at: usize| async move {
        Ok(Some(Loaded {
            input: at,
            mebibytes: 1,
        }))
    };
    pipeline.result(0, 8, load, &token).await.expect("first");

    token.cancel();
    // A loaded machine may have computed some before this point; only the running one follows.
    let before = gauge.computed.load(Ordering::SeqCst);
    assert!(pipeline.result(1, 8, load, &token).await.is_err());
    pipeline.clear().await;
    tokio::time::sleep(Duration::from_millis(150)).await;

    let computed = gauge.computed.load(Ordering::SeqCst);
    assert!(computed <= before + 1, "{before} then {computed}");
}
