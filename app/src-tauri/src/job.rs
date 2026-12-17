// used from Task 6
#![allow(dead_code)]

use crate::library::{read_json, write_json_atomic};
use crate::worker::Worker;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Instant;

pub enum JobEvent {
    Progress {
        step: String,
        value: f64,
        message: String,
    },
    Updated(Value),
}

pub const STEPS: [&str; 6] = ["tags", "identify", "tuning", "beats", "separate", "chords"];

/// True when every step key is present and none holds an error.
pub fn is_complete(a: &Value) -> bool {
    STEPS
        .iter()
        .all(|s| a.get(s).is_some_and(|v| v.get("error").is_none()))
}

// A skipped chords step reruns, because separate may succeed next time.
fn is_done(a: &Value, step: &str) -> bool {
    a.get(step)
        .is_some_and(|v| v.get("error").is_none() && v.get("skipped").is_none())
}

pub fn run_analysis(
    worker: &mut Worker,
    source: &Path,
    sha: &str,
    dir: &Path,
    emit: &mut dyn FnMut(JobEvent),
) -> Value {
    let out = dir.join("analysis.json");
    let mut a = read_json(&out).unwrap_or_else(
        || json!({"schemaVersion": 1, "source": {"path": source.to_string_lossy(), "sha256": sha}}),
    );
    if a.get("timings_s").is_none() {
        a["timings_s"] = json!({});
    }
    for step in STEPS {
        if is_done(&a, step) {
            continue;
        }
        let started = Instant::now();
        let params = match step {
            "separate" => json!({"path": source, "out_dir": dir.join("stems")}),
            "chords" => match a.get("stems").and_then(Value::as_object) {
                Some(stems) => {
                    let abs = |n: &str| stems.get(n).and_then(Value::as_str).map(|r| dir.join(r));
                    let pick: Option<Vec<_>> = ["bass", "guitar", "piano", "other"]
                        .iter()
                        .map(|n| abs(n).map(|p| (*n, p)))
                        .collect();
                    match pick {
                        Some(p) => {
                            json!({"stems": p.into_iter().collect::<std::collections::BTreeMap<_, _>>()})
                        }
                        None => Value::Null,
                    }
                }
                None => Value::Null,
            },
            _ => json!({"path": source}),
        };
        let result = if params.is_null() {
            // separate failed or lacks a stem the chord model needs
            Ok(json!({"skipped": "no stems"}))
        } else {
            worker.request(step, params, &mut |value, message| {
                emit(JobEvent::Progress {
                    step: step.to_string(),
                    value,
                    message: message.to_string(),
                })
            })
        };
        match result {
            Ok(mut v) if step == "separate" => {
                if let Some(stems) = v.as_object_mut().and_then(|o| o.remove("stems")) {
                    let rel: serde_json::Map<String, Value> = stems
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter_map(|(n, p)| {
                            let p = Path::new(p.as_str()?);
                            let r = p.strip_prefix(dir).unwrap_or(p);
                            Some((n.clone(), json!(r.to_string_lossy().replace('\\', "/"))))
                        })
                        .collect();
                    a["stems"] = Value::Object(rel);
                }
                a[step] = v;
            }
            Ok(v) => a[step] = v,
            Err(e) => a[step] = json!({"error": e}),
        }
        a["timings_s"][step] = json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0);
        let _ = write_json_atomic(&out, &a);
        emit(JobEvent::Updated(a.clone()));
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::analysis_dir;
    use std::collections::BTreeSet;
    use std::f32::consts::TAU;

    fn chord_fixture(path: &Path) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44100,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        let chords: [[f32; 3]; 4] = [
            [261.63, 329.63, 392.0], // C
            [392.0, 493.88, 587.33], // G
            [220.0, 261.63, 329.63], // Am
            [174.61, 220.0, 261.63], // F
        ];
        for i in 0..44100 * 8 {
            let t = i as f32 / 44100.0;
            let s: f32 = chords[(i / 88200) as usize]
                .iter()
                .map(|f| 0.1 * (TAU * f * t).sin())
                .sum();
            w.write_sample(s).unwrap();
            w.write_sample(s).unwrap();
        }
        w.finalize().unwrap();
    }

    fn progress_count(w: &mut Worker, src: &Path, dir: &Path) -> (usize, Value) {
        let mut n = 0;
        let a = run_analysis(w, src, "sha", dir, &mut |e| {
            if matches!(e, JobEvent::Progress { .. }) {
                n += 1;
            }
        });
        (n, a)
    }

    #[test]
    #[ignore = "slow: runs the full pipeline"]
    fn full_run_writes_all_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("c.wav");
        chord_fixture(&src);
        let dir = tmp.path().join("song");
        let mut w = Worker::spawn(&analysis_dir()).unwrap();
        let (_, a) = progress_count(&mut w, &src, &dir);
        assert!(is_complete(&a), "{a}");
        assert_eq!(read_json(&dir.join("analysis.json")).unwrap(), a);
        assert_eq!(a["schemaVersion"], 1);
        assert_eq!(a["source"]["sha256"], "sha");
        assert_eq!(a["stems"]["vocals"], "stems/vocals.wav");
        assert_eq!(a["stems"].as_object().unwrap().len(), 6);
        for rel in a["stems"].as_object().unwrap().values() {
            assert!(dir.join(rel.as_str().unwrap()).is_file());
        }
        assert!(a["separate"].get("stems").is_none());
        assert!(!a["chords"]["chords"].as_array().unwrap().is_empty());
        assert_eq!(a["timings_s"].as_object().unwrap().len(), 6);
    }

    #[test]
    #[ignore = "slow: runs the full pipeline"]
    fn rerun_and_resume() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("c.wav");
        chord_fixture(&src);
        let dir = tmp.path().join("song");
        let mut w = Worker::spawn(&analysis_dir()).unwrap();
        let (n, _) = progress_count(&mut w, &src, &dir);
        assert!(n > 0);
        let (n, _) = progress_count(&mut w, &src, &dir);
        assert_eq!(n, 0, "finished steps must be skipped");
        // resumes_from_missing_step
        let mut a = read_json(&dir.join("analysis.json")).unwrap();
        a.as_object_mut().unwrap().remove("chords");
        write_json_atomic(&dir.join("analysis.json"), &a).unwrap();
        let mut steps = BTreeSet::new();
        let a = run_analysis(&mut w, &src, "sha", &dir, &mut |e| {
            if let JobEvent::Progress { step, .. } = e {
                steps.insert(step);
            }
        });
        assert_eq!(steps, BTreeSet::from(["chords".to_string()]));
        assert!(is_complete(&a));
    }

    #[test]
    fn bad_source_records_errors_and_does_not_panic() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("missing.wav");
        let dir = tmp.path().join("song");
        let mut w = Worker::spawn(&analysis_dir()).unwrap();
        let (_, a) = progress_count(&mut w, &src, &dir);
        assert!(!is_complete(&a));
        assert!(a["tags"]["error"].is_string());
        assert!(a["separate"]["error"].is_string());
        assert_eq!(a["chords"], json!({"skipped": "no stems"}));
    }

    fn keys(v: &Value, skip_timings: bool) -> BTreeSet<String> {
        fn walk(v: &Value, prefix: &str, out: &mut BTreeSet<String>) {
            match v {
                Value::Object(o) => {
                    for (k, c) in o {
                        let p = format!("{prefix}/{k}");
                        out.insert(p.clone());
                        walk(c, &p, out);
                    }
                }
                Value::Array(a) => {
                    if let Some(f) = a.first() {
                        walk(f, &format!("{prefix}[]"), out);
                    }
                }
                _ => {}
            }
        }
        let mut out = BTreeSet::new();
        walk(v, "", &mut out);
        if skip_timings {
            out.retain(|k| !k.starts_with("/timings_s/"));
        }
        out
    }

    #[test]
    #[ignore = "slow: runs the full pipeline"]
    fn shape_matches_cli() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("c.wav");
        chord_fixture(&src);
        let dir = tmp.path().join("song");
        let mut w = Worker::spawn(&analysis_dir()).unwrap();
        let (_, ours) = progress_count(&mut w, &src, &dir);
        let cli_dir = tmp.path().join("cli");
        let st = std::process::Command::new("uv")
            .args(["run", "--project"])
            .arg(analysis_dir())
            .arg("mutor-analyze")
            .arg(&src)
            .arg(&cli_dir)
            .status()
            .unwrap();
        assert!(st.success());
        let theirs = read_json(&cli_dir.join("analysis.json")).unwrap();
        assert!(keys(&theirs, true).contains("/stems"));
        assert_eq!(keys(&ours, true), keys(&theirs, true));
    }
}
