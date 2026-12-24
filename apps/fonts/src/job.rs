//! One background job (install, remove or refresh) on a std thread, so the UI never blocks.

use crate::catalog::{Catalogue, Family};
use crate::install::Installer;
use crate::net::Transport;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobState {
    pub family_id: String,
    pub done: u64,
    pub total: u64,
    /// `Some` once the job ended: `Ok`, or the friendly error message.
    pub finished: Option<Result<(), String>>,
    pub cancelled: bool,
}

pub struct Job {
    state: Arc<Mutex<JobState>>,
    cancel: Arc<AtomicBool>,
    catalogue: Arc<Mutex<Option<Catalogue>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Job {
    fn spawn(
        family_id: &str,
        total: u64,
        run: impl FnOnce(&Mutex<JobState>, &AtomicBool, &Mutex<Option<Catalogue>>) -> Result<(), String>
            + Send
            + 'static,
    ) -> Job {
        let state = Arc::new(Mutex::new(JobState {
            family_id: family_id.into(),
            total,
            ..Default::default()
        }));
        let job = Job {
            state: state.clone(),
            cancel: Arc::new(AtomicBool::new(false)),
            catalogue: Arc::new(Mutex::new(None)),
        };
        let (cancel, cat) = (job.cancel.clone(), job.catalogue.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(&state, &cancel, &cat)
            }))
            .unwrap_or_else(|_| Err("Something went wrong.".into()));
            let mut g = lock(&state);
            g.cancelled = cancel.load(Ordering::Relaxed) && r.is_err();
            g.finished = Some(r);
        });
        job
    }

    pub fn start_install(
        installer: Arc<Installer>,
        family: Family,
        transport: Arc<dyn Transport + Send + Sync>,
    ) -> Job {
        Job::spawn(
            &family.id.clone(),
            family.total_size(),
            move |st, cancel, _| {
                installer
                    .install(
                        &family,
                        &*transport,
                        &mut |p| {
                            let mut g = lock(st);
                            g.done = p.done;
                            g.total = p.total;
                        },
                        cancel,
                    )
                    .map_err(|e| e.message())
            },
        )
    }

    pub fn start_remove(installer: Arc<Installer>, family: Family) -> Job {
        Job::spawn(&family.id.clone(), 0, move |_, _, _| {
            installer.remove(&family).map_err(|e| e.message())
        })
    }

    /// Fetch the signed catalogue; a newer one is available from `take_catalogue()` afterwards.
    pub fn start_refresh(
        transport: Arc<dyn Transport + Send + Sync>,
        base: String,
        pubkey: String,
        cache_dir: PathBuf,
        current_version: u64,
    ) -> Job {
        Job::spawn("", 0, move |_, _, out| {
            let r =
                crate::refresh::refresh(&*transport, &base, &pubkey, &cache_dir, current_version)
                    .map_err(|e| e.message())?;
            *lock(out) = r;
            Ok(())
        })
    }

    pub fn snapshot(&self) -> JobState {
        lock(&self.state).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_finished(&self) -> bool {
        lock(&self.state).finished.is_some()
    }

    /// The newer catalogue a finished refresh found, once.
    pub fn take_catalogue(&self) -> Option<Catalogue> {
        lock(&self.catalogue).take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use std::time::{Duration, Instant};

    fn wait(j: &Job) -> JobState {
        let t = Instant::now();
        while !j.is_finished() {
            assert!(t.elapsed() < Duration::from_secs(20), "job hung");
            std::thread::sleep(Duration::from_millis(5));
        }
        j.snapshot()
    }

    fn family(font: &[u8], t: &FakeTransport) -> Family {
        use crate::catalog::*;
        t.put("https://h/a", font.to_vec());
        t.put("https://h/l", b"lic".to_vec());
        Family {
            id: "zed".into(),
            name: "Zed".into(),
            category: Category::Mono,
            scripts: vec![],
            designer: String::new(),
            description: String::new(),
            licence: "OFL".into(),
            homepage: String::new(),
            licence_file: LicenceFile {
                file: "Zed-LICENSE.txt".into(),
                url: "https://h/l".into(),
                sha256: sha(b"lic"),
                size: 3,
            },
            files: vec![FontFile {
                face: Face::Regular,
                file: "Zed-Regular.ttf".into(),
                url: "https://h/a".into(),
                sha256: sha(font),
                size: font.len() as u64,
            }],
            preview: None,
            sample: None,
        }
    }

    #[test]
    fn install_job_runs_in_background_and_reports() {
        let Some(p) = bitter() else { return };
        let font = std::fs::read(p).unwrap();
        let d = tempfile::tempdir().unwrap();
        let t = Arc::new(FakeTransport::new());
        let fam = family(&font, &t);
        let inst = Arc::new(Installer::new(&d.path().join("b"), &d.path().join("a")));
        let job = Job::start_install(inst.clone(), fam.clone(), t);
        let s = wait(&job);
        assert_eq!(s.finished, Some(Ok(())));
        assert_eq!(s.done, s.total);
        assert_eq!(s.family_id, "zed");
        let job = Job::start_remove(inst.clone(), fam.clone());
        assert_eq!(wait(&job).finished, Some(Ok(())));
        assert_eq!(inst.status(&fam), crate::install::Status::NotInstalled);
    }

    #[test]
    fn failing_and_cancelled_jobs_give_messages() {
        let d = tempfile::tempdir().unwrap();
        let t = Arc::new(FakeTransport::new());
        let fam = family(&blob(100), &t);
        t.fail("https://h/l", crate::net::NetError::Offline);
        let inst = Arc::new(Installer::new(&d.path().join("b"), &d.path().join("a")));
        let s = wait(&Job::start_install(inst.clone(), fam.clone(), t.clone()));
        assert_eq!(s.finished, Some(Err("No internet connection.".into())));
        t.clear_failures();
        let job = Job::start_install(inst, fam, t);
        job.cancel();
        let s = wait(&job);
        // Either it was cancelled before finishing, or it finished first with a bad font.
        assert!(s.finished.as_ref().unwrap().is_err());
    }
}
