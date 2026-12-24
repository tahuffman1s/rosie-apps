//! Pty + child process, nonblocking, behind a small API.

use crate::keys::{encode_key, Key, Mods};
use crate::Terminal;
use std::ffi::CString;
use std::io;
use std::os::fd::RawFd;

#[derive(Debug, PartialEq, Eq)]
pub enum PtyRead {
    /// n bytes were read into the buffer.
    Data(usize),
    /// Nothing available now.
    Empty,
    /// The child side is closed.
    Closed,
}

pub struct Pty {
    master: RawFd,
    pid: libc::pid_t,
    exited: Option<i32>,
}

fn last() -> io::Error {
    io::Error::last_os_error()
}

fn find_exe(cmd: &str) -> Option<String> {
    if cmd.contains('/') {
        return Some(cmd.to_string());
    }
    let path = std::env::var("PATH").unwrap_or_else(|_| "/bin:/usr/bin".into());
    for dir in path.split(':') {
        let p = format!("{}/{}", if dir.is_empty() { "." } else { dir }, cmd);
        if let Ok(cp) = CString::new(p.clone()) {
            if unsafe { libc::access(cp.as_ptr(), libc::X_OK) } == 0 {
                return Some(p);
            }
        }
    }
    None
}

impl Pty {
    /// Spawn `argv` (argv[0] looked up in PATH) on a new pty. `TERM` is set to `term`.
    pub fn spawn(argv: &[&str], term: &str, cols: u16, rows: u16) -> io::Result<Pty> {
        if argv.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty argv"));
        }
        let exe = find_exe(argv[0])
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "command not found"))?;
        let c_exe =
            CString::new(exe).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let c_args: Vec<CString> = argv
            .iter()
            .map(|a| CString::new(*a))
            .collect::<Result<_, _>>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let mut env: Vec<CString> = std::env::vars()
            .filter(|(k, _)| k != "TERM" && k != "COLUMNS" && k != "LINES")
            .filter_map(|(k, v)| CString::new(format!("{k}={v}")).ok())
            .collect();
        env.push(CString::new(format!("TERM={term}")).unwrap());
        let mut argp: Vec<*const libc::c_char> = c_args.iter().map(|c| c.as_ptr()).collect();
        argp.push(std::ptr::null());
        let mut envp: Vec<*const libc::c_char> = env.iter().map(|c| c.as_ptr()).collect();
        envp.push(std::ptr::null());

        unsafe {
            let m = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            if m < 0 {
                return Err(last());
            }
            if libc::grantpt(m) < 0 || libc::unlockpt(m) < 0 {
                let e = last();
                libc::close(m);
                return Err(e);
            }
            let mut name = [0 as libc::c_char; 128];
            if libc::ptsname_r(m, name.as_mut_ptr(), name.len()) != 0 {
                let e = last();
                libc::close(m);
                return Err(e);
            }
            let ws = libc::winsize {
                ws_row: rows,
                ws_col: cols,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            libc::ioctl(m, libc::TIOCSWINSZ, &ws);
            libc::fcntl(m, libc::F_SETFD, libc::FD_CLOEXEC);
            let fl = libc::fcntl(m, libc::F_GETFL);
            libc::fcntl(m, libc::F_SETFL, fl | libc::O_NONBLOCK);

            let pid = libc::fork();
            if pid < 0 {
                let e = last();
                libc::close(m);
                return Err(e);
            }
            if pid == 0 {
                // Child: only async-signal-safe calls from here.
                libc::setsid();
                let s = libc::open(name.as_ptr(), libc::O_RDWR);
                if s < 0 {
                    libc::_exit(127);
                }
                libc::ioctl(s, libc::TIOCSCTTY as _, 0);
                libc::dup2(s, 0);
                libc::dup2(s, 1);
                libc::dup2(s, 2);
                if s > 2 {
                    libc::close(s);
                }
                libc::close(m);
                libc::execve(c_exe.as_ptr(), argp.as_ptr(), envp.as_ptr());
                libc::_exit(127);
            }
            Ok(Pty {
                master: m,
                pid,
                exited: None,
            })
        }
    }

    /// Spawn /bin/sh with TERM=xterm.
    pub fn spawn_shell(cols: u16, rows: u16) -> io::Result<Pty> {
        Pty::spawn(&["/bin/sh"], "xterm", cols, rows)
    }

    pub fn fd(&self) -> RawFd {
        self.master
    }

    pub fn pid(&self) -> i32 {
        self.pid
    }

    /// Nonblocking read.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<PtyRead> {
        loop {
            let n = unsafe { libc::read(self.master, buf.as_mut_ptr() as *mut _, buf.len()) };
            if n > 0 {
                return Ok(PtyRead::Data(n as usize));
            }
            if n == 0 {
                return Ok(PtyRead::Closed);
            }
            let e = last();
            match e.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::EAGAIN) => return Ok(PtyRead::Empty),
                Some(libc::EIO) => return Ok(PtyRead::Closed),
                _ => return Err(e),
            }
        }
    }

    /// Wait up to `ms` for output to be readable (or the child side to close).
    pub fn wait_readable(&self, ms: i32) -> bool {
        let mut p = libc::pollfd {
            fd: self.master,
            events: libc::POLLIN,
            revents: 0,
        };
        unsafe { libc::poll(&mut p, 1, ms) > 0 }
    }

    /// Write all bytes, waiting briefly if the pty is full.
    pub fn write_all(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            let n = unsafe { libc::write(self.master, data.as_ptr() as *const _, data.len()) };
            if n >= 0 {
                data = &data[n as usize..];
                continue;
            }
            let e = last();
            match e.raw_os_error() {
                Some(libc::EINTR) => {}
                Some(libc::EAGAIN) => {
                    let mut p = libc::pollfd {
                        fd: self.master,
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    unsafe { libc::poll(&mut p, 1, 100) };
                }
                _ => return Err(e),
            }
        }
        Ok(())
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        let ws = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        if unsafe { libc::ioctl(self.master, libc::TIOCSWINSZ, &ws) } < 0 {
            return Err(last());
        }
        Ok(())
    }

    /// Exit status once the child has exited (nonblocking); signals map to 128+sig.
    pub fn try_wait(&mut self) -> Option<i32> {
        if self.exited.is_none() {
            let mut st = 0;
            let r = unsafe { libc::waitpid(self.pid, &mut st, libc::WNOHANG) };
            if r == self.pid {
                self.exited = Some(if libc::WIFEXITED(st) {
                    libc::WEXITSTATUS(st)
                } else {
                    128 + libc::WTERMSIG(st)
                });
            }
        }
        self.exited
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.master);
            if self.try_wait().is_none() {
                libc::kill(self.pid, libc::SIGHUP);
                libc::kill(self.pid, libc::SIGCONT);
                // Reap without blocking forever.
                for _ in 0..20 {
                    if self.try_wait().is_some() {
                        return;
                    }
                    libc::usleep(10_000);
                }
                libc::kill(self.pid, libc::SIGKILL);
                libc::waitpid(self.pid, std::ptr::null_mut(), 0);
            }
        }
    }
}

/// A pty and the terminal model fed from it.
pub struct Session {
    pub pty: Pty,
    pub term: Terminal,
}

impl Session {
    pub fn new(argv: &[&str], cols: u16, rows: u16, scrollback: usize) -> io::Result<Session> {
        Ok(Session {
            pty: Pty::spawn(argv, "xterm", cols, rows)?,
            term: Terminal::new(cols, rows, scrollback),
        })
    }

    pub fn shell(cols: u16, rows: u16, scrollback: usize) -> io::Result<Session> {
        Session::new(&["/bin/sh"], cols, rows, scrollback)
    }

    /// Read everything currently available into the screen and send any replies
    /// (cursor position reports etc.) back. Returns Ok(false) once the child side closed.
    pub fn pump(&mut self) -> io::Result<bool> {
        let mut buf = [0u8; 4096];
        let mut open = true;
        loop {
            match self.pty.read(&mut buf)? {
                PtyRead::Data(n) => self.term.feed(&buf[..n]),
                PtyRead::Empty => break,
                PtyRead::Closed => {
                    open = false;
                    break;
                }
            }
        }
        let reply = self.term.screen.take_responses();
        if !reply.is_empty() {
            self.pty.write_all(&reply)?;
        }
        Ok(open)
    }

    pub fn send_key(&mut self, key: Key, mods: Mods) -> io::Result<()> {
        let b = encode_key(key, mods, self.term.screen.app_cursor());
        self.pty.write_all(&b)
    }

    pub fn send_bytes(&mut self, b: &[u8]) -> io::Result<()> {
        self.pty.write_all(b)
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.term.resize(cols, rows);
        self.pty.resize(cols, rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn run(argv: &[&str]) -> (Session, Option<i32>) {
        let mut s = Session::new(argv, 40, 10, 100).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        let mut open = true;
        while open && Instant::now() < end {
            open = s.pump().unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut code = None;
        while code.is_none() && Instant::now() < end {
            code = s.pty.try_wait();
            std::thread::sleep(Duration::from_millis(5));
        }
        (s, code)
    }

    #[test]
    fn echo_command() {
        let (s, code) = run(&["/bin/sh", "-c", "echo hello"]);
        assert_eq!(code, Some(0));
        assert_eq!(s.term.screen.row_text(0), "hello");
        assert_eq!(s.term.screen.cursor(), (1, 0)); // onlcr turned \n into CR LF
    }

    #[test]
    fn term_and_size() {
        let (s, _) = run(&["/bin/sh", "-c", "echo $TERM; stty size"]);
        assert_eq!(s.term.screen.row_text(0), "xterm");
        assert_eq!(s.term.screen.row_text(1), "10 40");
    }

    #[test]
    fn interactive_shell() {
        let mut s = Session::shell(40, 10, 100).unwrap();
        s.send_bytes(b"echo $((6*7))\rexit\r").unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while s.pump().unwrap() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        let all: Vec<String> = (0..10).map(|r| s.term.screen.row_text(r)).collect();
        // Typed-ahead input may be echoed before the prompt, so "42" can follow "$ ".
        assert!(
            all.iter().any(|l| l.trim_start_matches("$ ") == "42"),
            "{all:?}"
        );
    }

    #[test]
    fn missing_command() {
        assert!(Pty::spawn(&["/nonexistent/x"], "xterm", 80, 24).is_ok());
        assert!(Pty::spawn(&["definitely-not-a-command-xyz"], "xterm", 80, 24).is_err());
    }
}
