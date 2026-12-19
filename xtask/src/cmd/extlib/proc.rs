//! Running a command with a timeout while collecting its output (like
//! Python's `subprocess.run(..., timeout=T)`).

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub struct Output {
    /// None on timeout; else the exit status, or -N for death by signal N
    pub rc: Option<i32>,
    /// stdout (with stderr interleaved when `merge` was set)
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    pub fn timed_out(&self) -> bool {
        self.rc.is_none()
    }
}

type Buf = Arc<Mutex<Vec<u8>>>;

fn reader(mut r: impl Read + Send + 'static) -> (Buf, JoinHandle<()>) {
    let buf: Buf = Arc::default();
    let b = buf.clone();
    let h = std::thread::spawn(move || {
        let mut chunk = [0u8; 65536];
        loop {
            match r.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => b.lock().unwrap().extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    (buf, h)
}

/// run `cmd` (stdin from /dev/null); after `timeout` it is killed and the
/// output read so far is returned with `rc` None
pub fn run(cmd: &mut Command, timeout: Duration, merge: bool) -> std::io::Result<Output> {
    cmd.stdin(Stdio::null());
    let mut readers = Vec::new();
    let mut child = if merge {
        let (r, w) = std::io::pipe()?;
        cmd.stdout(w.try_clone()?).stderr(w);
        let c = cmd.spawn();
        // drop the parent's copies of the write end (held by `cmd`), or
        // the reader never sees the end of the output
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        let c = c?;
        readers.push(reader(r));
        c
    } else {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut c = cmd.spawn()?;
        readers.push(reader(c.stdout.take().unwrap()));
        readers.push(reader(c.stderr.take().unwrap()));
        c
    };
    let start = Instant::now();
    let mut nap = Duration::from_millis(1);
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(nap.min(timeout.saturating_sub(start.elapsed())));
        nap = (nap * 2).min(Duration::from_millis(20));
    };
    let take = |b: &Buf| std::mem::take(&mut *b.lock().unwrap());
    let mut bufs = Vec::new();
    if status.is_some() {
        // read everything (until every writer closed the pipe)
        for (b, h) in readers {
            let _ = h.join();
            bufs.push(take(&b));
        }
    } else {
        // killed: what was written so far; do not wait for descendants
        // that may still hold the pipe
        let until = Instant::now() + Duration::from_millis(200);
        while readers.iter().any(|(_, h)| !h.is_finished()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        for (b, _) in &readers {
            bufs.push(take(b));
        }
    }
    let rc = status.map(|s| {
        use std::os::unix::process::ExitStatusExt;
        s.code().unwrap_or_else(|| -s.signal().unwrap_or(0))
    });
    let mut it = bufs.into_iter();
    let stdout = it.next().unwrap_or_default();
    let stderr = it.next().unwrap_or_default();
    Ok(Output { rc, stdout, stderr })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_and_timeout() {
        let o = run(
            Command::new("sh").args(["-c", "echo a; echo b >&2; exit 3"]),
            Duration::from_secs(10),
            true,
        )
        .unwrap();
        assert_eq!(o.rc, Some(3));
        assert_eq!(o.stdout, b"a\nb\n");
        let o = run(
            Command::new("sh").args(["-c", "echo x; echo y >&2"]),
            Duration::from_secs(10),
            false,
        )
        .unwrap();
        assert_eq!((o.stdout.as_slice(), o.stderr.as_slice()), (&b"x\n"[..], &b"y\n"[..]));
        let o = run(
            Command::new("sh").args(["-c", "echo p; exec sleep 5"]),
            Duration::from_millis(300),
            true,
        )
        .unwrap();
        assert!(o.timed_out());
        assert_eq!(o.stdout, b"p\n");
        let o = run(
            Command::new("sh").args(["-c", "kill -9 $$"]),
            Duration::from_secs(10),
            true,
        )
        .unwrap();
        assert_eq!(o.rc, Some(-9));
    }
}
