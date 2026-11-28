//! Общий канал событий с ограничением на число непрочитанных отчётов.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::time::Duration;

use crate::Event;

/// Сколько отчётов может ждать получателя: около секунды при 1000 отчётах/с.
const REPORT_LIMIT: usize = 1024;

/// Отправляющая сторона. Отправка никогда не блокируется: лишние входные отчёты
/// отбрасываются, остальные события доставляются всегда (они редкие).
#[derive(Clone)]
pub struct Events {
    sender: Sender<Event>,
    /// Отчётов в очереди. Пропадает вместе с получателем.
    queued: Weak<AtomicUsize>,
}

pub struct Incoming {
    receiver: Receiver<Event>,
    queued: Arc<AtomicUsize>,
}

pub fn channel() -> (Events, Incoming) {
    let (sender, receiver) = mpsc::channel();
    let queued = Arc::new(AtomicUsize::new(0));
    let events = Events {
        sender,
        queued: Arc::downgrade(&queued),
    };
    (events, Incoming { receiver, queued })
}

impl Events {
    /// Присылает [`Event::Wake`]. `false`, если получатель закрыт.
    pub fn wake(&self) -> bool {
        self.send(Event::Wake)
    }

    /// `false`, если получатель закрыт.
    pub(crate) fn send(&self, event: Event) -> bool {
        let Some(queued) = self.queued.upgrade() else {
            return false;
        };
        // место занимается заранее и возвращается, если очередь полна
        if matches!(event, Event::Report { .. })
            && queued.fetch_add(1, Ordering::Relaxed) >= REPORT_LIMIT
        {
            queued.fetch_sub(1, Ordering::Relaxed);
            return true;
        }
        self.sender.send(event).is_ok()
    }
}

impl Incoming {
    /// Ждёт событие. С `None` ждёт без срока и без таймера.
    pub fn recv(&self, timeout: Option<Duration>) -> Result<Event, RecvTimeoutError> {
        let event = match timeout {
            Some(timeout) => self.receiver.recv_timeout(timeout)?,
            None => self.receiver.recv()?,
        };
        if matches!(event, Event::Report { .. }) {
            self.queued.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(event)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn report() -> Event {
        Event::Report {
            source: 0,
            at: Instant::now(),
            data: Vec::new(),
        }
    }

    fn drain(incoming: &Incoming) -> Vec<Event> {
        std::iter::from_fn(|| incoming.recv(Some(Duration::ZERO)).ok()).collect()
    }

    #[test]
    fn overflow_drops_only_reports() {
        let (events, incoming) = channel();
        for _ in 0..REPORT_LIMIT + 10 {
            assert!(events.send(report()));
        }
        assert!(events.send(Event::Arrived));
        let got = drain(&incoming);
        assert_eq!(got.len(), REPORT_LIMIT + 1);
        assert!(matches!(got.last(), Some(Event::Arrived)));
        // после чтения место освобождается
        assert!(events.send(report()));
        assert_eq!(drain(&incoming).len(), 1);
    }

    #[test]
    fn closed_receiver_is_reported_even_when_full() {
        let (events, incoming) = channel();
        for _ in 0..REPORT_LIMIT {
            events.send(report());
        }
        drop(incoming);
        assert!(!events.send(report()));
    }
}
