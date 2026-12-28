use std::fs;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::thread;

fn socket() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|dir| PathBuf::from(dir).join("dream-control-center.sock"))
}

pub fn wake_running() -> bool {
    socket().is_some_and(|path| UnixStream::connect(path).is_ok())
}

pub fn listen(on_wake: impl Fn() + Send + 'static) {
    let Some(path) = socket() else {
        return;
    };
    let _ = fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };
    thread::spawn(move || {
        for connection in listener.incoming() {
            if connection.is_ok() {
                on_wake();
            }
        }
    });
}

pub fn stop_listening() {
    if let Some(path) = socket() {
        let _ = fs::remove_file(path);
    }
}
