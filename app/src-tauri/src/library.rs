use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Per-song saved settings, stored as `session.json` in the song folder.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub schema_version: u32,
    pub source: String,
    /// Indexed like the track list.
    pub gains: Vec<f32>,
    pub muted: Vec<bool>,
    pub soloed: Vec<bool>,
    pub speed: f32,
    /// Track names the per-track vectors were saved for.
    #[serde(default)]
    pub tracks: Vec<String>,
    /// Loop region in seconds, since the device rate can change.
    pub loop_s: Option<(f64, f64)>,
}

impl Session {
    pub fn new(source: String) -> Self {
        Self {
            schema_version: 1,
            source,
            gains: Vec::new(),
            muted: Vec::new(),
            soloed: Vec::new(),
            speed: 1.0,
            tracks: Vec::new(),
            loop_s: None,
        }
    }
}

pub fn library_root() -> PathBuf {
    dirs::audio_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Music")))
        .unwrap_or_default()
        .join("mutor")
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub fn song_dir(root: &Path, sha: &str) -> PathBuf {
    root.join(sha)
}

/// Writes to `<path>.tmp` and renames it over `path`, so a crash never leaves a half-written file.
pub fn write_json_atomic(path: &Path, value: &serde_json::Value) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    {
        let mut file = File::create(&tmp)?;
        file.write_all(&serde_json::to_vec_pretty(value).map_err(io::Error::other)?)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)
}

pub fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn load_session(dir: &Path) -> Option<Session> {
    serde_json::from_value(read_json(&dir.join("session.json"))?).ok()
}

pub fn save_session(dir: &Path, s: &Session) -> io::Result<()> {
    let value = serde_json::to_value(s).map_err(io::Error::other)?;
    write_json_atomic(&dir.join("session.json"), &value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_known_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc.bin");
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn song_dir_is_root_slash_sha() {
        assert_eq!(
            song_dir(Path::new("root"), "abc"),
            Path::new("root").join("abc")
        );
    }

    #[test]
    fn atomic_write_then_read_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("data.json");
        let value = serde_json::json!({ "x": 1, "name": "mutor" });
        write_json_atomic(&path, &value).unwrap();
        assert_eq!(read_json(&path), Some(value));
        assert!(!dir.path().join("nested").join("data.json.tmp").exists());
    }

    #[test]
    fn read_json_invalid_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.json");
        std::fs::write(&path, "not json {").unwrap();
        assert_eq!(read_json(&path), None);
        assert_eq!(read_json(&dir.path().join("missing.json")), None);
    }

    #[test]
    fn session_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session {
            schema_version: 1,
            source: "C:/Music/song.mp3".to_string(),
            gains: vec![1.0, 0.5],
            muted: vec![false, true],
            soloed: vec![true, false],
            speed: 0.75,
            tracks: vec!["Mix".to_string()],
            loop_s: Some((30.0, 45.5)),
        };
        save_session(dir.path(), &session).unwrap();
        assert_eq!(load_session(dir.path()), Some(session));
    }

    #[test]
    fn new_session_has_defaults() {
        let s = Session::new("a.mp3".to_string());
        assert_eq!(s.schema_version, 1);
        assert_eq!(s.speed, 1.0);
        assert!(s.gains.is_empty() && s.muted.is_empty() && s.soloed.is_empty());
        assert_eq!(s.loop_s, None);
    }

    #[test]
    fn sha256_does_not_modify_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.bin");
        std::fs::write(&path, vec![7u8; 3 * (1 << 20) + 17]).unwrap();
        let before_bytes = std::fs::read(&path).unwrap();
        let before_mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        sha256_file(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before_bytes);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before_mtime
        );
    }
}
