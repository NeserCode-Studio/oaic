use std::{
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    task::{Context, Poll, Waker},
    thread,
    time::Instant,
};

#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    state: Arc<CancellationState>,
}

#[derive(Debug, Default)]
struct CancellationState {
    cancelled: AtomicBool,
    waiters: Mutex<Vec<Waker>>,
}

impl CancellationToken {
    pub fn cancel(&self) {
        self.state.cancelled.store(true, Ordering::Release);
        for waker in self
            .state
            .waiters
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .drain(..)
        {
            waker.wake();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::Acquire)
    }

    fn register(&self, waker: &Waker) {
        let mut waiters = self
            .state
            .waiters
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !waiters.iter().any(|waiter| waiter.will_wake(waker)) {
            waiters.push(waker.clone());
        }
    }
}

pub(crate) enum Race<T> {
    Ready(T),
    TimedOut,
    Cancelled,
}

pub(crate) async fn run_cancellable<T>(
    future: impl Future<Output = T>,
    deadline: Instant,
    cancellation: &CancellationToken,
) -> Race<T> {
    let mut future = Box::pin(future);
    let mut timer = Timer::at(deadline);
    std::future::poll_fn(|context| {
        if cancellation.is_cancelled() {
            return Poll::Ready(Race::Cancelled);
        }
        cancellation.register(context.waker());
        if let Poll::Ready(value) = future.as_mut().poll(context) {
            return Poll::Ready(Race::Ready(value));
        }
        match Pin::new(&mut timer).poll(context) {
            Poll::Ready(()) => Poll::Ready(Race::TimedOut),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

pub(crate) async fn sleep_until(deadline: Instant, cancellation: &CancellationToken) -> bool {
    let mut timer = Timer::at(deadline);
    std::future::poll_fn(|context| {
        if cancellation.is_cancelled() {
            Poll::Ready(false)
        } else {
            cancellation.register(context.waker());
            Pin::new(&mut timer).poll(context).map(|()| true)
        }
    })
    .await
}

pub(crate) async fn join2<A, B>(
    left: impl Future<Output = A>,
    right: impl Future<Output = B>,
) -> (A, B) {
    let mut left = Box::pin(left);
    let mut right = Box::pin(right);
    let mut left_output = None;
    let mut right_output = None;
    std::future::poll_fn(|context| {
        if left_output.is_none() {
            if let Poll::Ready(value) = left.as_mut().poll(context) {
                left_output = Some(value);
            }
        }
        if right_output.is_none() {
            if let Poll::Ready(value) = right.as_mut().poll(context) {
                right_output = Some(value);
            }
        }
        if left_output.is_some() && right_output.is_some() {
            Poll::Ready((
                left_output.take().expect("left output is present"),
                right_output.take().expect("right output is present"),
            ))
        } else {
            Poll::Pending
        }
    })
    .await
}

struct Timer {
    deadline: Instant,
    state: Option<Arc<TimerState>>,
}

struct TimerState {
    completed: AtomicBool,
    waker: std::sync::Mutex<Option<Waker>>,
}

impl Timer {
    fn at(deadline: Instant) -> Self {
        Self {
            deadline,
            state: None,
        }
    }
}

impl Future for Timer {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        if self.deadline <= Instant::now() {
            return Poll::Ready(());
        }
        let deadline = self.deadline;
        let state = self.state.get_or_insert_with(|| {
            let state = Arc::new(TimerState {
                completed: AtomicBool::new(false),
                waker: std::sync::Mutex::new(None),
            });
            let worker_state = Arc::clone(&state);
            thread::spawn(move || {
                thread::sleep(deadline.saturating_duration_since(Instant::now()));
                worker_state.completed.store(true, Ordering::Release);
                if let Some(waker) = worker_state
                    .waker
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take()
                {
                    waker.wake();
                }
            });
            state
        });
        if state.completed.load(Ordering::Acquire) {
            return Poll::Ready(());
        }
        *state
            .waker
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(context.waker().clone());
        if state.completed.load(Ordering::Acquire) || self.deadline <= Instant::now() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn joins_independently_completed_futures() {
        let output = tauri::async_runtime::block_on(join2(async { 1 }, async { 2 }));
        assert_eq!(output, (1, 2));
    }

    #[test]
    fn cancellation_preempts_a_pending_operation() {
        let cancellation = CancellationToken::default();
        cancellation.cancel();
        let output = tauri::async_runtime::block_on(run_cancellable(
            std::future::pending::<()>(),
            Instant::now() + Duration::from_secs(1),
            &cancellation,
        ));
        assert!(matches!(output, Race::Cancelled));
    }

    #[test]
    fn cancelling_from_another_thread_wakes_a_pending_operation() {
        let cancellation = CancellationToken::default();
        let worker_cancellation = cancellation.clone();
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            worker_cancellation.cancel();
        });
        let output = tauri::async_runtime::block_on(run_cancellable(
            std::future::pending::<()>(),
            Instant::now() + Duration::from_secs(1),
            &cancellation,
        ));
        worker.join().expect("cancellation thread");
        assert!(matches!(output, Race::Cancelled));
    }
}
