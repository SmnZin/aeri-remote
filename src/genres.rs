use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

const GENRES_FILE: &str = "aeri-remote-genres.json";
const MAX_GENRES: usize = 10;
pub const HISTORY_GENRE_ID: &str = "historial";

static RNG_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackEntry {
    pub id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub cover_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenreBucket {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub tracks: Vec<TrackEntry>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedData {
    #[serde(default)]
    genres: Vec<GenreBucket>,
}

#[derive(Clone, Debug, Serialize)]
pub struct GenreSummary {
    pub id: String,
    pub name: String,
    pub color: String,
    pub count: usize,
    pub tracks: Vec<TrackEntry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct GenresResponse {
    pub genres: Vec<GenreSummary>,
    pub history_available: bool,
    pub history_count: usize,
    pub history_path: Option<String>,
    pub last_genre_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PickedTrack {
    pub genre_id: String,
    pub genre_name: String,
    pub color: String,
    pub track: TrackEntry,
}

#[derive(Clone)]
pub struct GenreStore {
    inner: Arc<Mutex<StoreInner>>,
}

#[derive(Debug)]
pub enum GenreError {
    Invalid(&'static str),
    Persistence(std::io::Error),
}

impl From<std::io::Error> for GenreError {
    fn from(error: std::io::Error) -> Self {
        Self::Persistence(error)
    }
}

struct StoreInner {
    file_path: PathBuf,
    history_db: Option<PathBuf>,
    genres: Vec<GenreBucket>,
    last_genre_id: Option<String>,
}

fn default_genres() -> Vec<GenreBucket> {
    vec![
        GenreBucket {
            id: "dnb".into(),
            name: "Drum & Bass".into(),
            color: "#00d4ff".into(),
            tracks: Vec::new(),
        },
        GenreBucket {
            id: "rock-chileno".into(),
            name: "Rock Chileno".into(),
            color: "#ff453a".into(),
            tracks: Vec::new(),
        },
        GenreBucket {
            id: "trap-rap".into(),
            name: "Trap / Rap".into(),
            color: "#bf5af2".into(),
            tracks: Vec::new(),
        },
        GenreBucket {
            id: "electronica".into(),
            name: "Electrónica".into(),
            color: "#30d158".into(),
            tracks: Vec::new(),
        },
        GenreBucket {
            id: "chill".into(),
            name: "Chill / Lo-Fi".into(),
            color: "#ffd60a".into(),
            tracks: Vec::new(),
        },
        GenreBucket {
            id: "otros".into(),
            name: "Otros".into(),
            color: "#ff9f0a".into(),
            tracks: Vec::new(),
        },
    ]
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        let lower = match ch.to_ascii_lowercase() {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c => c,
        };
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-').to_owned();
    if trimmed.is_empty() {
        format!("genero-{}", random_index(9999))
    } else {
        trimmed
    }
}

fn random_index(len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = RNG_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut h = RandomState::new().build_hasher();
    h.write_u128(nanos);
    h.write_u64(seq);
    (h.finish() as usize) % len
}

fn genres_file_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join(GENRES_FILE);
        }
    }
    PathBuf::from(GENRES_FILE)
}

pub fn detect_history_db(explicit: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return p.exists().then_some(p);
    }

    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("data").join("history.db"));
            candidates.push(dir.join("history.db"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("data").join("history.db"));
            }
        }
    }
    candidates.push(PathBuf::from("data").join("history.db"));
    candidates.push(PathBuf::from("history.db"));

    for env_key in ["APPDATA", "LOCALAPPDATA", "XDG_DATA_HOME"] {
        if let Ok(base) = std::env::var(env_key) {
            let b = PathBuf::from(base);
            candidates.push(b.join("Aeri").join("data").join("history.db"));
            candidates.push(b.join("ytm-rs").join("data").join("history.db"));
            candidates.push(b.join("Aeri").join("history.db"));
            candidates.push(b.join("ytm-rs").join("history.db"));
        }
    }

    if let Ok(home) = std::env::var("HOME") {
        let h = PathBuf::from(home);
        candidates.push(h.join(".local/share/ytm-rs/history.db"));
        candidates.push(h.join(".local/share/Aeri/history.db"));
    }

    candidates.into_iter().find(|p| p.is_file())
}

fn open_history_readonly(path: &Path) -> Option<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags).ok()?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(500));
    let _ = conn.pragma_update(None, "query_only", true);
    Some(conn)
}

fn query_history_count(path: &Path) -> usize {
    let Some(conn) = open_history_readonly(path) else {
        return 0;
    };
    conn.query_row("SELECT COUNT(*) FROM songs", [], |r| r.get::<_, i64>(0))
        .ok()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
}

fn query_random_history_track(path: &Path, exclude_id: Option<&str>) -> Option<TrackEntry> {
    let conn = open_history_readonly(path)?;
    let exclude = exclude_id.unwrap_or("");

    // Prefer songs actually listened to (not instantly skipped), excluding the current song.
    let preferred_sql = "
        SELECT s.id, s.title, COALESCE(GROUP_CONCAT(sa.name, ', '), '') AS artist, s.art
        FROM songs s
        LEFT JOIN song_artists sa ON sa.song_id = s.id
        WHERE s.id != ?1
          AND EXISTS (
              SELECT 1 FROM plays p
              WHERE p.song_id = s.id AND (p.ended = 'done' OR p.heard_ms >= 30000)
          )
        GROUP BY s.id
        ORDER BY RANDOM()
        LIMIT 1
    ";

    let fallback_sql = "
        SELECT s.id, s.title, COALESCE(GROUP_CONCAT(sa.name, ', '), '') AS artist, s.art
        FROM songs s
        LEFT JOIN song_artists sa ON sa.song_id = s.id
        WHERE s.id != ?1
        GROUP BY s.id
        ORDER BY RANDOM()
        LIMIT 1
    ";

    let row_mapper = |r: &rusqlite::Row<'_>| {
        Ok(TrackEntry {
            id: r.get(0)?,
            title: r.get(1)?,
            artist: r.get(2)?,
            cover_url: r.get(3)?,
        })
    };

    if let Ok(track) = conn.query_row(preferred_sql, [exclude], row_mapper) {
        return Some(track);
    }
    conn.query_row(fallback_sql, [exclude], row_mapper).ok()
}

fn load_genres(path: &Path) -> Vec<GenreBucket> {
    match std::fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<PersistedData>(&raw) {
            Ok(data) => data.genres,
            Err(_) => {
                // Also support legacy/bare array format if edited manually.
                serde_json::from_str::<Vec<GenreBucket>>(&raw)
                    .ok()
                    .unwrap_or_else(default_genres)
            }
        },
        Err(_) => {
            let defaults = default_genres();
            let _ = save_genres(path, &defaults);
            defaults
        }
    }
}

fn save_genres(path: &Path, genres: &[GenreBucket]) -> std::io::Result<()> {
    let data = PersistedData {
        genres: genres.to_vec(),
    };
    let json = serde_json::to_string_pretty(&data)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

const PALETTE: &[&str] = &[
    "#00d4ff", "#ff453a", "#bf5af2", "#30d158", "#ffd60a", "#ff9f0a", "#64d2ff", "#ff375f",
    "#5e5ce6", "#32ade6",
];

impl GenreStore {
    pub fn load(explicit_history_db: Option<PathBuf>) -> Self {
        Self::load_at(genres_file_path(), explicit_history_db)
    }

    pub fn load_at(file_path: PathBuf, explicit_history_db: Option<PathBuf>) -> Self {
        let history_db = detect_history_db(explicit_history_db);
        let genres = load_genres(&file_path);
        Self {
            inner: Arc::new(Mutex::new(StoreInner {
                file_path,
                history_db,
                genres,
                last_genre_id: None,
            })),
        }
    }

    pub fn history_status(&self) -> (Option<String>, usize) {
        let path = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .history_db
            .clone();
        match path {
            Some(p) => {
                let count = query_history_count(&p);
                (Some(p.display().to_string()), count)
            }
            None => (None, 0),
        }
    }

    pub fn summary(&self) -> GenresResponse {
        let (genres, history_db, last_genre_id) = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let summaries = inner
                .genres
                .iter()
                .map(|g| GenreSummary {
                    id: g.id.clone(),
                    name: g.name.clone(),
                    color: g.color.clone(),
                    count: g.tracks.len(),
                    tracks: g.tracks.clone(),
                })
                .collect();
            (
                summaries,
                inner.history_db.clone(),
                inner.last_genre_id.clone(),
            )
        };

        let (history_available, history_count, history_path) = match history_db {
            Some(p) => {
                let count = query_history_count(&p);
                (count > 0, count, Some(p.display().to_string()))
            }
            None => (false, 0, None),
        };

        GenresResponse {
            genres,
            history_available,
            history_count,
            history_path,
            last_genre_id,
        }
    }

    pub fn create_genre(&self, name: &str, color: Option<&str>) -> Result<GenreBucket, GenreError> {
        let clean_name = name.trim();
        if clean_name.is_empty() || clean_name.chars().count() > 28 {
            return Err(GenreError::Invalid(
                "El nombre del género debe tener entre 1 y 28 caracteres",
            ));
        }

        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.genres.len() >= MAX_GENRES {
            return Err(GenreError::Invalid(
                "Máximo 10 géneros para mantener cómoda la rueda",
            ));
        }

        let base_id = slugify(clean_name);
        if base_id == HISTORY_GENRE_ID {
            return Err(GenreError::Invalid(
                "Ese nombre está reservado para el historial",
            ));
        }
        let mut id = base_id.clone();
        let mut suffix = 2;
        while inner.genres.iter().any(|g| g.id == id) {
            id = format!("{base_id}-{suffix}");
            suffix += 1;
        }

        let picked_color = color
            .map(str::trim)
            .filter(|c| c.starts_with('#') && (c.len() == 4 || c.len() == 7))
            .map(str::to_owned)
            .unwrap_or_else(|| PALETTE[inner.genres.len() % PALETTE.len()].to_owned());

        let bucket = GenreBucket {
            id,
            name: clean_name.to_owned(),
            color: picked_color,
            tracks: Vec::new(),
        };
        let mut genres = inner.genres.clone();
        genres.push(bucket.clone());
        save_genres(&inner.file_path, &genres)?;
        inner.genres = genres;
        Ok(bucket)
    }

    pub fn delete_genre(&self, genre_id: &str) -> Result<bool, GenreError> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut genres = inner.genres.clone();
        let before = genres.len();
        genres.retain(|g| g.id != genre_id);
        let removed = genres.len() < before;
        if removed {
            save_genres(&inner.file_path, &genres)?;
            inner.genres = genres;
            if inner.last_genre_id.as_deref() == Some(genre_id) {
                inner.last_genre_id = None;
            }
        }
        Ok(removed)
    }

    pub fn add_track(&self, genre_id: &str, track: TrackEntry) -> Result<bool, GenreError> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut genres = inner.genres.clone();
        let Some(bucket) = genres.iter_mut().find(|g| g.id == genre_id) else {
            return Err(GenreError::Invalid("Género no encontrado"));
        };
        if bucket.tracks.iter().any(|t| t.id == track.id) {
            return Ok(false);
        }
        bucket.tracks.push(track);
        save_genres(&inner.file_path, &genres)?;
        inner.genres = genres;
        Ok(true)
    }

    pub fn remove_track(&self, genre_id: &str, track_id: &str) -> Result<bool, GenreError> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut genres = inner.genres.clone();
        let Some(bucket) = genres.iter_mut().find(|g| g.id == genre_id) else {
            return Err(GenreError::Invalid("Género no encontrado"));
        };
        let before = bucket.tracks.len();
        bucket.tracks.retain(|t| t.id != track_id);
        let removed = bucket.tracks.len() < before;
        if removed {
            save_genres(&inner.file_path, &genres)?;
            inner.genres = genres;
        }
        Ok(removed)
    }

    /// Pick a random track from the requested genre (or from a *different* genre than last time
    /// when `requested_genre` is `None`). Falls back to `history.db` when appropriate.
    pub fn pick_random(
        &self,
        requested_genre: Option<&str>,
        current_song_id: Option<&str>,
    ) -> Result<PickedTrack, &'static str> {
        let (target_req, history_db, picked_from_bucket) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());

            if requested_genre == Some(HISTORY_GENRE_ID) {
                (Some(HISTORY_GENRE_ID), inner.history_db.clone(), None)
            } else if let Some(gid) = requested_genre {
                let Some(bucket) = inner.genres.iter().find(|g| g.id == gid) else {
                    return Err("Género no encontrado");
                };
                if bucket.tracks.is_empty() {
                    return Err("Ese género aún no tiene canciones. Guarda alguna con el botón de etiqueta.");
                }
                let track = pick_track_avoiding(&bucket.tracks, current_song_id);
                let result = PickedTrack {
                    genre_id: bucket.id.clone(),
                    genre_name: bucket.name.clone(),
                    color: bucket.color.clone(),
                    track,
                };
                inner.last_genre_id = Some(bucket.id.clone());
                (None, None, Some(result))
            } else {
                // Short tap: switch to a DIFFERENT genre than last time!
                let non_empty: Vec<usize> = inner
                    .genres
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| !g.tracks.is_empty())
                    .map(|(i, _)| i)
                    .collect();

                if !non_empty.is_empty() {
                    let different: Vec<usize> = non_empty
                        .iter()
                        .copied()
                        .filter(|&i| {
                            inner.last_genre_id.as_deref() != Some(inner.genres[i].id.as_str())
                        })
                        .collect();
                    let pool = if !different.is_empty() {
                        &different
                    } else {
                        &non_empty
                    };
                    let idx = pool[random_index(pool.len())];
                    let bucket = &inner.genres[idx];
                    let track = pick_track_avoiding(&bucket.tracks, current_song_id);
                    let result = PickedTrack {
                        genre_id: bucket.id.clone(),
                        genre_name: bucket.name.clone(),
                        color: bucket.color.clone(),
                        track,
                    };
                    inner.last_genre_id = Some(bucket.id.clone());
                    (None, None, Some(result))
                } else {
                    (Some(HISTORY_GENRE_ID), inner.history_db.clone(), None)
                }
            }
        };

        if let Some(picked) = picked_from_bucket {
            return Ok(picked);
        }

        if target_req == Some(HISTORY_GENRE_ID) {
            let Some(path) = history_db else {
                return Err(
                    "Aún no hay canciones en tus géneros ni se encontró history.db de Aeri.",
                );
            };
            let Some(track) = query_random_history_track(&path, current_song_id) else {
                return Err("Tu historial (history.db) aún no tiene canciones guardadas.");
            };
            self.inner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .last_genre_id = Some(HISTORY_GENRE_ID.to_owned());
            return Ok(PickedTrack {
                genre_id: HISTORY_GENRE_ID.into(),
                genre_name: "Historial".into(),
                color: "#64d2ff".into(),
                track,
            });
        }

        Err("No hay canciones disponibles para randomizar")
    }
}

fn pick_track_avoiding(tracks: &[TrackEntry], exclude_id: Option<&str>) -> TrackEntry {
    if tracks.len() > 1 {
        if let Some(excl) = exclude_id {
            let filtered: Vec<&TrackEntry> = tracks.iter().filter(|t| t.id != excl).collect();
            if !filtered.is_empty() {
                return filtered[random_index(filtered.len())].clone();
            }
        }
    }
    tracks[random_index(tracks.len())].clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("aeri-remote-test-{name}-{nanos}"))
    }

    #[test]
    fn genres_persist_and_switch_away_from_last_genre() {
        let path = temp_path("genres.json");
        let store = GenreStore::load_at(path.clone(), None);

        store
            .add_track(
                "dnb",
                TrackEntry {
                    id: "aaaaaaaaaaa".into(),
                    title: "DnB 1".into(),
                    artist: "Artist A".into(),
                    cover_url: None,
                },
            )
            .unwrap();
        store
            .add_track(
                "rock-chileno",
                TrackEntry {
                    id: "bbbbbbbbbbb".into(),
                    title: "Rock 1".into(),
                    artist: "Los Prisioneros".into(),
                    cover_url: None,
                },
            )
            .unwrap();

        let first = store.pick_random(None, None).unwrap();
        let second = store.pick_random(None, Some(&first.track.id)).unwrap();
        assert_ne!(first.genre_id, second.genre_id);

        // Reload from disk and verify persistence.
        let reloaded = GenreStore::load_at(path.clone(), None);
        let sum = reloaded.summary();
        let dnb = sum.genres.iter().find(|g| g.id == "dnb").unwrap();
        assert_eq!(dnb.count, 1);
        assert_eq!(dnb.tracks[0].title, "DnB 1");

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn failed_write_does_not_change_genres() {
        let parent = temp_path("not-a-directory");
        std::fs::write(&parent, "file").unwrap();
        let store = GenreStore::load_at(parent.join("genres.json"), None);
        let before = store.summary().genres.len();
        assert!(matches!(
            store.create_genre("Nuevo", None),
            Err(GenreError::Persistence(_))
        ));
        assert_eq!(store.summary().genres.len(), before);
        std::fs::remove_file(parent).unwrap();
    }

    #[test]
    fn deleting_all_genres_stays_empty_after_reload() {
        let path = temp_path("empty.json");
        let store = GenreStore::load_at(path.clone(), None);
        for genre in store.summary().genres {
            assert!(store.delete_genre(&genre.id).unwrap());
        }
        assert!(GenreStore::load_at(path.clone(), None)
            .summary()
            .genres
            .is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reads_random_song_from_ytm_rs_history_db() {
        let dir = temp_path("hist");
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("history.db");
        let genres_path = dir.join("genres.json");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE songs (id TEXT PRIMARY KEY, title TEXT NOT NULL, album_id TEXT, album TEXT, length_ms INTEGER, art TEXT);
                 CREATE TABLE song_artists (song_id TEXT NOT NULL, pos INTEGER NOT NULL, artist_id TEXT, name TEXT NOT NULL, PRIMARY KEY (song_id, pos));
                 CREATE TABLE plays (id INTEGER PRIMARY KEY, song_id TEXT NOT NULL, account TEXT, started_ms INTEGER NOT NULL, utc_offset_min INTEGER NOT NULL, heard_ms INTEGER NOT NULL DEFAULT 0, length_ms INTEGER, ended TEXT NOT NULL DEFAULT 'open', ended_ms INTEGER, context TEXT, context_id TEXT);
                 INSERT INTO songs VALUES ('dQw4w9WgXcQ', 'Song A', NULL, 'Alb', 200000, 'https://example.com/a.jpg');
                 INSERT INTO song_artists VALUES ('dQw4w9WgXcQ', 0, NULL, 'Artist A');
                 INSERT INTO plays VALUES (1, 'dQw4w9WgXcQ', NULL, 1000, 0, 120000, 200000, 'done', 2000, NULL, NULL);
                 INSERT INTO songs VALUES ('abc12345678', 'Song B', NULL, 'Alb', 180000, NULL);
                 INSERT INTO song_artists VALUES ('abc12345678', 0, NULL, 'Artist B');
                 INSERT INTO plays VALUES (2, 'abc12345678', NULL, 3000, 0, 180000, 180000, 'done', 4000, NULL, NULL);",
            )
            .unwrap();
        }

        let store = GenreStore::load_at(genres_path, Some(db_path));
        let sum = store.summary();
        assert!(sum.history_available);
        assert_eq!(sum.history_count, 2);

        let picked = store
            .pick_random(Some(HISTORY_GENRE_ID), Some("dQw4w9WgXcQ"))
            .unwrap();
        assert_eq!(picked.track.id, "abc12345678");
        assert_eq!(picked.track.artist, "Artist B");

        let _ = std::fs::remove_dir_all(dir);
    }
}
