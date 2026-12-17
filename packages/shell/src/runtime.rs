//! The async runtime for the services that want one (MPRIS over async zbus). Most services are
//! plain threads; this is for the ones written around async APIs, kept as they were.

use std::sync::LazyLock;
use std::time::Duration;

use futures::channel::mpsc;
use tokio::runtime::Runtime;

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("services")
        .enable_all()
        .build()
        .expect("tokio runtime")
});

/// Runs `future` on the services runtime.
pub fn spawn<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    RUNTIME.spawn(future)
}

/// Runs `future` on the services runtime and waits for it (only off the runtime's threads: the
/// launcher's headless preview).
pub fn block_on<F: Future>(future: F) -> F::Output {
    RUNTIME.block_on(future)
}

/// Runs `future` on the services runtime and forgets it.
pub fn detach<F>(future: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    drop(RUNTIME.spawn(future));
}

/// A stream of what `produce` sends, run on the services runtime with a channel of `capacity`.
/// `produce` stops (its sends fail) once the receiver is dropped.
pub fn stream<T, Fut>(capacity: usize, produce: impl FnOnce(mpsc::Sender<T>) -> Fut) -> mpsc::Receiver<T>
where
    T: Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let (tx, rx) = mpsc::channel(capacity);
    detach(produce(tx));
    rx
}

/// Hands each item of `stream` to `sink`, on the services runtime.
pub fn forward<T: Send + 'static>(stream: mpsc::Receiver<T>, sink: impl Fn(T) + Send + 'static) {
    use futures::StreamExt;
    detach(async move {
        let mut stream = stream;
        while let Some(item) = stream.next().await {
            sink(item);
        }
    });
}

/// [`forward`] for an unbounded channel.
pub fn forward_unbounded<T: Send + 'static>(stream: mpsc::UnboundedReceiver<T>, sink: impl Fn(T) + Send + 'static) {
    use futures::StreamExt;
    detach(async move {
        let mut stream = stream;
        while let Some(item) = stream.next().await {
            sink(item);
        }
    });
}

/// Runs `run` for as long as anyone listens on `out`, restarting it `retry` after it fails, so a
/// daemon that restarts or starts late is picked up again. Logs each distinct failure once.
pub async fn supervise<T, Fut>(name: &str, retry: Duration, out: mpsc::Sender<T>, run: impl Fn(mpsc::Sender<T>) -> Fut)
where
    Fut: Future<Output = crate::services::Result>,
{
    let mut last_error = String::new();
    while !out.is_closed() {
        if let Err(e) = run(out.clone()).await {
            let e = e.to_string();
            if e != last_error {
                eprintln!("{name}: {e}");
                last_error = e;
            }
        }
        tokio::time::sleep(retry).await;
    }
}
