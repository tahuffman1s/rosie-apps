//! The engine's process: its command line, and the pipe the DevTools protocol runs on.

use crate::settings::Settings;
use serde_json::Value;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// `chromium --as-nobody <program> <arguments>`: runs the program as the user "nobody".
///
/// Everything on eros runs as root, and its kernel has none of what Chromium builds its
/// sandbox from (namespaces, seccomp). So at least the processes that run pages are not
/// root: they cannot write to the books, the panel, the settings or another process.
pub const AS_NOBODY: &str = "--as-nobody";

/// Where the page is and how it is drawn.
pub struct Start<'a> {
    pub engine: &'a Path,
    pub data: &'a Path,
    pub screen: &'a Path,
    /// The view, in CSS pixels.
    pub size: (u32, u32),
    pub settings: &'a Settings,
    /// Hosts not to load from.
    pub blocked: &'a str,
    /// The engine's version.
    pub version: &'a str,
}

/// The engine's arguments.
pub fn arguments(s: &Start) -> Vec<String> {
    let mut a: Vec<String> = [
        "--remote-debugging-pipe",
        "--no-sandbox",
        // One process draws and talks to the network, one runs the pages.
        "--in-process-gpu",
        "--disable-gpu",
        "--renderer-process-limit=1",
        "--disable-site-isolation-trials",
        "--enable-low-end-device-mode",
        "--js-flags=--max-old-space-size=160 --optimize-for-size",
        "--disk-cache-size=50331648",
        // Nothing moves by itself on paper.
        "--disable-smooth-scrolling",
        "--force-prefers-reduced-motion",
        "--blink-settings=caretBlinkInterval=0",
        "--hide-scrollbars",
        "--autoplay-policy=user-gesture-required",
        "--mute-audio",
        // Nothing is sent or fetched that no page asked for.
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-sync",
        "--no-pings",
        "--disable-crash-reporter",
        // One picture for each the panel can show; it takes 260 ms for one.
        "--eros-frame-ms=125",
        "--font-render-hinting=none",
        "--disable-lcd-text",
        "--disable-cookie-encryption",
    ]
    .map(String::from)
    .to_vec();
    a.push(
        "--disable-features=NetworkServiceSandbox,SpareRendererForSitePerProcess,BackForwardCache,Prerender2,\
         MediaRouter,OptimizationHints,Translate,AudioServiceOutOfProcess,IsolateOrigins,site-per-process"
            .replace(' ', ""),
    );
    a.push("--enable-features=NetworkServiceInProcess2".into());
    a.push(format!("--eros-screen={}", s.screen.display()));
    a.push(format!("--user-agent={}", crate::page::agent(s.version)));
    a.push(format!(
        "--user-data-dir={}",
        s.data.join("profile").display()
    ));
    a.push(format!("--window-size={},{}", s.size.0, s.size.1));
    a.push(format!(
        "--force-device-scale-factor={}",
        s.settings.scale as f32 / 100.0
    ));
    if s.settings.block {
        let rules: Vec<String> = hosts(s.blocked)
            .flat_map(|h| [format!("MAP {h} ^NOTFOUND"), format!("MAP *.{h} ^NOTFOUND")])
            .collect();
        if !rules.is_empty() {
            a.push(format!("--host-resolver-rules={}", rules.join(",")));
        }
    }
    a
}

fn hosts(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
}

pub enum Heard {
    Message(Value),
    /// The engine is gone.
    End,
    Nothing,
}

pub struct Engine {
    child: Child,
    to: Option<File>,
    from: Receiver<Value>,
    /// `EROS_CHROMIUM_TRACE` is set: write down what is said.
    trace: bool,
}

impl Engine {
    pub fn start(s: &Start) -> io::Result<Engine> {
        std::fs::create_dir_all(s.data.join("profile"))?;
        let mut args = arguments(s);
        // For trying it on a computer: "qemu-arm -L <root>" in front of it.
        let runner = std::env::var("EROS_CHROMIUM_RUNNER").unwrap_or_default();
        if runner.is_empty() {
            let me = std::env::current_exe()?;
            args.push(format!(
                "--renderer-cmd-prefix={} {AS_NOBODY}",
                me.display()
            ));
        } else {
            args.extend([
                "--no-zygote".into(),
                format!("--renderer-cmd-prefix={runner}"),
            ]);
        }
        // The protocol wants the pipe on descriptors 3 and 4; the shell puts it there.
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exec \"$@\" 3<&0 4>&1 </dev/null >&2", "sh"])
            .args(runner.split_whitespace())
            .arg(s.engine.join("headless_shell"))
            .args(args)
            .env("FONTCONFIG_FILE", s.engine.join("fonts.conf"))
            .env("XDG_CACHE_HOME", s.data.join("cache"))
            .env("HOME", s.data)
            .current_dir(s.engine)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let gone = || io::Error::other("no pipe to the engine");
        let to = File::from(OwnedFd::from(child.stdin.take().ok_or_else(gone)?));
        let out = child.stdout.take().ok_or_else(gone)?;
        let (tx, from) = channel();
        std::thread::spawn(move || {
            let mut out = BufReader::with_capacity(1 << 16, out);
            let mut buf = Vec::new();
            while out.read_until(0, &mut buf).is_ok_and(|n| n > 0) {
                buf.pop();
                match serde_json::from_slice(&buf) {
                    Ok(v) => {
                        if tx.send(v).is_err() {
                            break;
                        }
                    }
                    Err(e) => eprintln!("chromium: a message that is not JSON: {e}"),
                }
                buf.clear();
            }
        });
        Ok(Engine {
            child,
            to: Some(to),
            from,
            trace: std::env::var_os("EROS_CHROMIUM_TRACE").is_some(),
        })
    }

    pub fn send(&mut self, message: &str) {
        if self.trace {
            eprintln!("> {message}");
        }
        if let Some(to) = &mut self.to {
            let mut b = Vec::with_capacity(message.len() + 1);
            b.extend_from_slice(message.as_bytes());
            b.push(0);
            if let Err(e) = to.write_all(&b) {
                eprintln!("chromium: the engine does not listen: {e}");
                self.to = None;
            }
        }
    }

    pub fn hear(&mut self) -> Heard {
        match self.from.try_recv() {
            Ok(v) => {
                if self.trace {
                    eprintln!("< {v}");
                }
                Heard::Message(v)
            }
            Err(TryRecvError::Empty) => Heard::Nothing,
            Err(TryRecvError::Disconnected) => Heard::End,
        }
    }
}

impl Drop for Engine {
    /// It writes its cookies when it is asked to leave. Rosie gives an app two seconds.
    fn drop(&mut self) {
        self.send(r#"{"id":4000000000,"method":"Browser.close"}"#);
        self.to = None;
        let until = Instant::now() + Duration::from_millis(1400);
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    fn start<'a>(d: &'a Path, settings: &'a Settings) -> Start<'a> {
        Start {
            engine: d,
            data: d,
            screen: Path::new("/dev/shm/x"),
            size: (550, 693),
            settings,
            blocked: "# ads\nads.test  # one\n\n",
            version: "159.0.8154.112",
        }
    }

    #[test]
    fn the_command_line() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Settings::load(d.path());
        let a = arguments(&start(d.path(), &s));
        for want in [
            "--force-device-scale-factor=1.5",
            "--window-size=550,693",
            "--eros-screen=/dev/shm/x",
            "--host-resolver-rules=MAP ads.test ^NOTFOUND,MAP *.ads.test ^NOTFOUND",
        ] {
            assert!(a.iter().any(|x| x == want), "{want} in {a:?}");
        }
        assert!(a
            .iter()
            .filter(|x| x.starts_with("--disable-features="))
            .all(|x| !x.contains(' ')));
        s.block = false;
        assert!(!arguments(&start(d.path(), &s))
            .iter()
            .any(|x| x.starts_with("--host-resolver-rules")));
    }

    /// The pipe, with a shell script for an engine: it answers on 4 what it hears on 3.
    #[test]
    fn talks_on_descriptors_three_and_four() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("headless_shell");
        std::fs::write(&exe, "#!/bin/sh\nexec cat <&3 >&4\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let s = Settings::load(d.path());
        let mut e = Engine::start(&start(d.path(), &s)).unwrap();
        e.send(r#"{"id":1}"#);
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match e.hear() {
                Heard::Message(v) => break assert_eq!(v, json!({"id": 1})),
                Heard::End => panic!("it ended"),
                Heard::Nothing => assert!(Instant::now() < until, "no answer"),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let t = Instant::now();
        drop(e);
        assert!(
            t.elapsed() < Duration::from_millis(1300),
            "it leaves when the pipe closes"
        );
    }
}
