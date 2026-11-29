//! Локальный UDP Telemetry API (Tier 2 Adaptive Triggers & Lightbar, 127.0.0.1).
//! Принимает JSON-пакеты от модов/внешних мостов без блокировки главного потока.

use std::io;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use padlite_core::{UdpPacket, UDP_MAX_PACKET};
use padlite_device::Events;

use crate::engine::Command;

const POLL_TIMEOUT: Duration = Duration::from_millis(250);

pub struct UdpListener {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl UdpListener {
    pub fn start(port: u16, commands: Sender<Command>, events: Events) -> io::Result<UdpListener> {
        let socket = UdpSocket::bind(("127.0.0.1", port))?;
        socket.set_read_timeout(Some(POLL_TIMEOUT))?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::Builder::new()
            .name("padlite-udp".into())
            .spawn(move || {
                let mut buf = [0u8; UDP_MAX_PACKET + 1];
                while !flag.load(Ordering::Relaxed) {
                    match socket.recv_from(&mut buf) {
                        Ok((len, addr)) if addr.ip().is_loopback() && len <= UDP_MAX_PACKET => {
                            if let Ok(packet) = UdpPacket::from_bytes(&buf[..len]) {
                                if commands.send(Command::Udp(packet)).is_ok() {
                                    events.wake();
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => {
                            thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })?;
        Ok(UdpListener {
            port,
            stop,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for UdpListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
