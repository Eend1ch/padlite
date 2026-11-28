//! synthetic: фальшивый сервер шлёт клиенту мусор и обрывки, которые настоящий
//! PipeServer послать не может (SPEC, «Интерфейсы волны 4»).
mod common;

use common::*;
use padlite_client::Client;
use padlite_core::*;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};

/// Один экземпляр канала с синхронным дескриптором: сервер только пишет.
fn listen(name: &str) -> File {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: имя завершено нулём, атрибуты по умолчанию.
    let handle = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1 << 16,
            1 << 16,
            0,
            std::ptr::null(),
        )
    };
    assert_ne!(
        handle,
        INVALID_HANDLE_VALUE,
        "{}",
        io::Error::last_os_error()
    );
    // SAFETY: новый дескриптор, владелец один.
    unsafe { File::from_raw_handle(handle) }
}

fn accept(pipe: &File) {
    // SAFETY: свой синхронный дескриптор канала.
    if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut()) } == 0 {
        let error = io::Error::last_os_error();
        assert_eq!(
            error.raw_os_error(),
            Some(ERROR_PIPE_CONNECTED as i32),
            "{error}"
        );
    }
}

fn connected() -> (File, Client, Events) {
    let name = unique_name();
    let server = listen(&name);
    let (client, events) = Events::connect(&name);
    accept(&server);
    (server, client, events)
}

fn line(message: &ServerMessage) -> Vec<u8> {
    format!("{}\n", message.to_line()).into_bytes()
}

#[test]
fn unparsable_lines_are_skipped() {
    timed(|| {
        let (mut server, _client, events) = connected();
        let mut data = Vec::new();
        for garbage in [
            &b"\n"[..],
            b"hello\n",
            b"{\n",
            b"{}\n",
            b"null\n",
            b"[1,2]\n",
            b"\xff\xfe\x00\x80\n",
            b"\0\0\0\0\n",
            b"{\"type\":\"from_the_future\",\"v\":1}\n",
            b"{\"type\":\"ok\",\"v\":1}\n",
            b"{\"type\":\"ok\",\"v\":1,\"id\":\n",
        ] {
            data.extend_from_slice(garbage);
        }
        data.extend(line(&ok(1)));
        data.extend_from_slice(b"garbage\n");
        data.extend(line(&ok(2)));
        server.write_all(&data).unwrap();
        assert_eq!(events.message(), ok(1));
        assert_eq!(events.message(), ok(2));
        events.nothing();
    });
}

#[test]
fn line_in_pieces_is_joined() {
    timed(|| {
        let (mut server, _client, events) = connected();
        let message = note("по частям: кириллица разрезается посередине буквы");
        for piece in line(&message).chunks(3) {
            server.write_all(piece).unwrap();
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(events.message(), message);
        events.nothing();
    });
}

#[test]
fn truncated_tail_then_close() {
    timed(|| {
        let (mut server, _client, events) = connected();
        let mut data = line(&ok(1));
        let tail = line(&note("обрыв"));
        data.extend_from_slice(&tail[..tail.len() / 2]);
        server.write_all(&data).unwrap();
        assert_eq!(events.message(), ok(1));
        drop(server);
        events.closed();
        events.nothing();
    });
}

#[test]
fn endless_line_closes_connection() {
    timed(|| {
        let (mut server, _client, events) = connected();
        let writer = thread::spawn(move || {
            // без '\n'; запись оборвётся, когда клиент закроет канал
            let chunk = vec![b'x'; 4096];
            for _ in 0..(MAX_LINE * 8 / chunk.len()) {
                if server.write_all(&chunk).is_err() {
                    break;
                }
            }
            server
        });
        events.closed();
        events.nothing();
        // канал сервера ещё открыт: закрыл именно клиент
        drop(writer.join().unwrap());
    });
}
