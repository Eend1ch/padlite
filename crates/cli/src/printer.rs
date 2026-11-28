//! Вывод в отдельном потоке: консоль может надолго задержать запись (выделение
//! мышью в режиме QuickEdit), а остановка эффектов ждать её не должна.

use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

/// Сколько ждать допечатывания при выходе.
const FLUSH_TIMEOUT: Duration = Duration::from_millis(500);

pub struct Printer {
    /// `None` только во время удаления.
    lines: Option<Sender<String>>,
    finished: Receiver<()>,
}

impl Printer {
    pub fn start() -> io::Result<Printer> {
        let (lines, incoming) = mpsc::channel::<String>();
        let (done, finished) = mpsc::channel();
        thread::Builder::new().spawn(move || {
            for line in incoming {
                say!("{line}");
            }
            // получатель мог уже не дождаться
            let _ = done.send(());
        })?;
        Ok(Printer {
            lines: Some(lines),
            finished,
        })
    }

    /// Не блокируется.
    pub fn print(&self, line: String) {
        if let Some(lines) = &self.lines {
            // поток живёт, пока жив отправитель
            let _ = lines.send(line);
        }
    }
}

impl Drop for Printer {
    fn drop(&mut self) {
        self.lines = None;
        let _ = self.finished.recv_timeout(FLUSH_TIMEOUT);
    }
}
