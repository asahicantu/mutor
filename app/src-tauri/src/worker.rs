// used from Task 4/6
#![allow(dead_code)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// shortcut: dev path; packaging plan bundles the worker
pub fn analysis_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../analysis");
    dir.canonicalize().unwrap_or(dir)
}

/// Client for the analysis worker child process (newline-delimited JSON).
pub struct Worker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    /// Closing the job kills the whole uv + python tree, even mid-task.
    #[cfg(windows)]
    _job: Job,
}

#[cfg(windows)]
struct Job(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Job {
    fn new_with(child: &Child) -> Result<Job, String> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return Err("cannot create job object".into());
            }
            let job = Job(h);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of_val(&info) as u32,
            );
            if ok == 0 || AssignProcessToJobObject(h, child.as_raw_handle() as _) == 0 {
                return Err("cannot assign worker to job object".into());
            }
            Ok(job)
        }
    }
}

// SAFETY: job handles are usable from any thread.
#[cfg(windows)]
unsafe impl Send for Job {}

const _: fn() = {
    fn assert_send<T: Send>() {}
    assert_send::<Worker>
};

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

impl Worker {
    pub fn spawn(analysis_dir: &Path) -> Result<Worker, String> {
        let mut cmd = Command::new("uv");
        cmd.args(["run", "--project"])
            .arg(analysis_dir)
            .arg("mutor-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
        let mut child = cmd.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("cannot start worker: uv not found ({e})"),
            _ => format!("cannot start worker: {e}"),
        })?;
        // accepted race: the child runs briefly before assignment (std cannot spawn suspended).
        #[cfg(windows)]
        let _job = Job::new_with(&child).inspect_err(|_| {
            let _ = child.kill();
        })?;
        let stdin = child.stdin.take().ok_or("no worker stdin")?;
        let stdout = child.stdout.take().ok_or("no worker stdout")?;
        let stderr = child.stderr.take().ok_or("no worker stderr")?;
        std::thread::spawn(move || {
            let mut r = BufReader::new(stderr);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match r.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => eprintln!("[worker] {}", String::from_utf8_lossy(&buf).trim_end()),
                }
            }
        });
        Ok(Worker {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 0,
            #[cfg(windows)]
            _job,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    #[cfg(test)]
    fn send_raw(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").unwrap();
        self.stdin.flush().unwrap();
    }

    pub fn request(
        &mut self,
        task: &str,
        params: Value,
        on_progress: &mut dyn FnMut(f64, &str),
    ) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id.to_string();
        let line = json!({"id": id, "task": task, "params": params}).to_string();
        writeln!(self.stdin, "{line}")
            .and_then(|_| self.stdin.flush())
            .map_err(|_| "worker exited".to_string())?;
        loop {
            let mut buf = Vec::new();
            match self.stdout.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => return Err("worker exited".into()),
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&buf).trim_end().to_string();
            let ev: Value =
                serde_json::from_str(&line).map_err(|_| format!("bad worker line: {line}"))?;
            // An id-less error (malformed request line) is fatal.
            if ev["id"].is_null() && ev["type"] == "error" {
                return Err(ev["error"].as_str().unwrap_or("worker error").to_string());
            }
            if ev["id"] != id {
                continue;
            }
            match ev["type"].as_str() {
                Some("progress") => on_progress(
                    ev["progress"].as_f64().unwrap_or(0.0),
                    ev["message"].as_str().unwrap_or(""),
                ),
                Some("result") => return Ok(ev["data"].clone()),
                Some("error") => {
                    return Err(ev["error"].as_str().unwrap_or("worker error").to_string());
                }
                _ => return Err(format!("bad worker line: {line}")),
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn worker() -> Worker {
        Worker::spawn(&analysis_dir()).unwrap()
    }

    /// (pid, parent pid) of every process.
    fn process_table() -> Vec<(u32, u32)> {
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command",
                "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId) $($_.ParentProcessId)\" }"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
            })
            .collect()
    }

    fn descendants(root: u32) -> Vec<u32> {
        let table = process_table();
        let mut found = vec![root];
        let mut i = 0;
        while i < found.len() {
            let p = found[i];
            found.extend(table.iter().filter(|(_, pp)| *pp == p).map(|(c, _)| *c));
            i += 1;
        }
        found
    }

    fn alive(pid: u32) -> bool {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .any(|w| w == pid.to_string())
    }

    #[test]
    fn ping_roundtrip() {
        let mut w = worker();
        let r = w.request("ping", json!({}), &mut |_, _| {}).unwrap();
        assert_eq!(r, json!({"pong": true}));
    }

    #[test]
    fn unknown_task_is_err() {
        let mut w = worker();
        assert!(w.request("nope", json!({}), &mut |_, _| {}).is_err());
    }

    #[test]
    fn tags_request_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wr = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..44100 {
            wr.write_sample(((i as f32 * 0.06).sin() * 8000.0) as i16)
                .unwrap();
        }
        wr.finalize().unwrap();
        let mut w = worker();
        let r = w
            .request(
                "tags",
                json!({"path": path.to_str().unwrap()}),
                &mut |_, _| {},
            )
            .unwrap();
        assert!(r.get("duration_s").is_some(), "{r}");
    }

    #[test]
    fn drop_kills_child() {
        let mut w = worker();
        w.request("ping", json!({}), &mut |_, _| {}).unwrap();
        let tree = descendants(w.pid());
        assert!(tree.len() >= 2, "expected uv plus python, got {tree:?}");
        drop(w);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let survivors: Vec<_> = tree.into_iter().filter(|p| alive(*p)).collect();
        assert!(survivors.is_empty(), "orphans: {survivors:?}");
    }

    #[test]
    fn drop_kills_busy_worker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wr = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..44100 * 60 {
            let v = ((i as f32 * 0.06).sin() * 8000.0) as i16;
            wr.write_sample(v).unwrap();
            wr.write_sample(v).unwrap();
        }
        wr.finalize().unwrap();
        let mut w = worker();
        let out = dir.path().join("stems");
        w.send_raw(
            &json!({"id": "x", "task": "separate",
                "params": {"path": path.to_str().unwrap(), "out_dir": out.to_str().unwrap()}})
            .to_string(),
        );
        std::thread::sleep(std::time::Duration::from_secs(2));
        let tree = descendants(w.pid());
        assert!(tree.len() >= 2, "expected uv plus python, got {tree:?}");
        drop(w);
        std::thread::sleep(std::time::Duration::from_secs(3));
        let survivors: Vec<_> = tree.into_iter().filter(|p| alive(*p)).collect();
        assert!(survivors.is_empty(), "orphans: {survivors:?}");
    }

    #[test]
    fn spawn_with_bad_dir_is_err() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = match Worker::spawn(&dir.path().join("missing")) {
            Err(_) => return,
            Ok(w) => w,
        };
        assert!(w.request("ping", json!({}), &mut |_, _| {}).is_err());
    }
}
