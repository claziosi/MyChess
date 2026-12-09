//! Stockfish 19 inside the application (GPLv3, see `Copying.txt`).
//!
//! Stockfish's own UCI loop runs on a background thread of the app; its
//! standard input and output are redirected to in-memory queues, so the app
//! talks UCI to it exactly as it would to a separate program, without any
//! executable to install.
//!
//! There is a single engine per process: [`Engine`] handles all talk to it.

use std::collections::VecDeque;
use std::os::raw::c_char;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// File name of the network (Apple bundle resource, Android asset).
pub const NET_FILE: &str = "nn-1a298aa575a0.nnue";

type ReadFn = extern "C" fn(*mut c_char, usize) -> usize;
type WriteFn = extern "C" fn(*const c_char, usize);

extern "C" {
    fn mychess_sf_set_net(data: *const u8, size: u32);
    fn mychess_sf_has_net() -> i32;
    fn mychess_sf_run(read: ReadFn, write: WriteFn) -> i32;
}

struct Io {
    input: Mutex<VecDeque<u8>>,
    input_ready: Condvar,
    partial: Mutex<Vec<u8>>,
    out_tx: Mutex<Sender<String>>,
    out_rx: Mutex<Receiver<String>>,
}

static IO: OnceLock<Io> = OnceLock::new();
/// Network bytes handed over at run time, kept until the engine loaded them.
static NET_BYTES: Mutex<Option<Vec<u8>>> = Mutex::new(None);
static STARTED: OnceLock<Result<(), String>> = OnceLock::new();

fn io() -> &'static Io {
    IO.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        Io {
            input: Mutex::new(VecDeque::new()),
            input_ready: Condvar::new(),
            partial: Mutex::new(Vec::new()),
            out_tx: Mutex::new(tx),
            out_rx: Mutex::new(rx),
        }
    })
}

extern "C" fn read_cb(buf: *mut c_char, cap: usize) -> usize {
    let io = io();
    let mut q = io.input.lock().unwrap();
    while q.is_empty() {
        q = io.input_ready.wait(q).unwrap();
    }
    let n = cap.min(q.len());
    for i in 0..n {
        // SAFETY: Stockfish's buffer holds `cap` bytes.
        unsafe { *buf.add(i) = q.pop_front().unwrap() as c_char };
    }
    n
}

extern "C" fn write_cb(buf: *const c_char, len: usize) {
    // SAFETY: Stockfish passes `len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(buf as *const u8, len) };
    let io = io();
    let mut partial = io.partial.lock().unwrap();
    for &b in bytes {
        if b == b'\n' {
            let line = String::from_utf8_lossy(&partial).trim_end().to_string();
            partial.clear();
            let _ = io.out_tx.lock().unwrap().send(line);
        } else {
            partial.push(b);
        }
    }
}

/// True when the network is compiled into this executable.
pub fn network_compiled_in() -> bool {
    cfg!(sf_net_compiled_in)
}

/// True when the engine has a network (compiled in or given at run time).
pub fn has_network() -> bool {
    // SAFETY: plain read of a pointer set before the engine starts.
    unsafe { mychess_sf_has_net() != 0 }
}

/// Hands over the network for builds that do not compile it in (the app
/// reads it from its bundle or assets). Call before [`Engine::start`].
pub fn set_network(bytes: Vec<u8>) {
    if STARTED.get().is_some() {
        return;
    }
    let mut slot = NET_BYTES.lock().unwrap();
    // SAFETY: the bytes stay in NET_BYTES until the engine has loaded them.
    unsafe { mychess_sf_set_net(bytes.as_ptr(), bytes.len() as u32) };
    *slot = Some(bytes);
}

/// Why the engine cannot run on this machine, if it cannot.
pub fn unsupported_reason() -> Option<&'static str> {
    #[cfg(target_arch = "x86_64")]
    {
        if !std::arch::is_x86_feature_detected!("avx2")
            || !std::arch::is_x86_feature_detected!("popcnt")
        {
            return Some("processeur sans AVX2");
        }
    }
    None
}

/// The in-app Stockfish. Cheap to create: every handle talks to the same
/// engine thread, started on first use and kept for the app's lifetime.
pub struct Engine {
    _private: (),
}

impl Engine {
    /// Starts the engine (once) and returns a handle.
    pub fn start() -> Result<Engine, String> {
        if let Some(r) = unsupported_reason() {
            return Err(r.to_string());
        }
        if !has_network() {
            return Err("réseau NNUE de Stockfish absent".to_string());
        }
        let r = STARTED.get_or_init(|| {
            io();
            std::thread::Builder::new()
                .name("stockfish".into())
                .stack_size(16 << 20)
                .spawn(|| {
                    // SAFETY: the callbacks live for the whole program.
                    unsafe { mychess_sf_run(read_cb, write_cb) };
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
        r.clone()?;
        let e = Engine { _private: () };
        // Once "uciok" is in, the network is loaded: its copy can go.
        e.drain();
        e.send("uci");
        loop {
            match e.recv_timeout(Duration::from_secs(60)) {
                Some(l) if l.starts_with("uciok") => break,
                Some(_) => {}
                None => return Err("Stockfish ne répond pas".to_string()),
            }
        }
        NET_BYTES.lock().unwrap().take();
        Ok(e)
    }

    /// Sends one UCI command.
    pub fn send(&self, cmd: &str) {
        let io = io();
        let mut q = io.input.lock().unwrap();
        q.extend(cmd.as_bytes());
        q.push_back(b'\n');
        io.input_ready.notify_all();
    }

    /// Next line written by the engine (blocks).
    pub fn recv(&self) -> Option<String> {
        io().out_rx.lock().unwrap().recv().ok()
    }

    /// Next line, or `None` after `timeout`.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<String> {
        io().out_rx.lock().unwrap().recv_timeout(timeout).ok()
    }

    /// Drops the lines nobody read (answers to an abandoned search...).
    pub fn drain(&self) {
        let rx = io().out_rx.lock().unwrap();
        while rx.try_recv().is_ok() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_a_move() {
        if !has_network() {
            return;
        }
        let e = Engine::start().expect("start");
        e.send("isready");
        while let Some(l) = e.recv() {
            if l == "readyok" {
                break;
            }
        }
        e.send("position startpos moves e2e4");
        e.send("go depth 10");
        let mut best = None;
        while let Some(l) = e.recv() {
            if let Some(m) = l.strip_prefix("bestmove ") {
                best = Some(m.split_whitespace().next().unwrap().to_string());
                break;
            }
        }
        let best = best.expect("bestmove");
        assert_eq!(best.len(), 4, "{best}");
    }
}
