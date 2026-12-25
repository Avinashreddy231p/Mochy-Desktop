// which youtube genres someone listens to, itunes knows an artist's genre and youtube doesn't, so top artists are looked up there once a session (ListeningGenres.kt)

use crate::youtube::models::MoodItem;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::Mutex;

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(8);
// itunes allows about 20 searches a minute, so the rest wait for the next visit (matching ArtistGenres.kt)
const MAX_LOOKUPS_PER_CALL: usize = 12;
const LOOKUP_GAP: Duration = Duration::from_millis(220);
// kept under the same name as the phone's disk cache
pub const GENRE_CACHE_FILE: &str = "recap_artist_genres.json";
pub const YEAR_CACHE_FILE: &str = "recap_track_years.json";

// persistent track release-year cache for the Music by Decade breakdown
pub struct TrackYearCache {
    path: PathBuf,
    known: Mutex<Option<HashMap<String, i32>>>,
}

impl TrackYearCache {
    pub fn open(path: PathBuf) -> Self {
        Self {
            path,
            known: Mutex::new(None),
        }
    }

    // looks up missing tracks via iTunes search (rate-limited, cached forever on disk)
    // each tuple is (song_id, title, artist)
    pub async fn look_up(&self, http: &Client, tracks: &[(String, String, String)]) -> HashMap<String, i32> {
        let mut guard = self.known.lock().await;
        let current = guard.get_or_insert_with(|| {
            fs::read(&self.path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<HashMap<String, i32>>(&bytes).ok())
                .unwrap_or_default()
        });
        let before = current.len();
        let mut asked = 0usize;
        for (id, title, artist) in tracks {
            if id.is_empty() || current.contains_key(id) {
                continue;
            }
            if asked >= MAX_LOOKUPS_PER_CALL {
                break;
            }
            if asked > 0 {
                tokio::time::sleep(LOOKUP_GAP).await;
            }
            asked += 1;
            if let Some(year) = ask_itunes_year(http, title, artist).await {
                current.insert(id.clone(), year);
            }
        }
        let snapshot = current.clone();
        let changed = current.len() != before;
        drop(guard);
        if changed {
            if let Ok(bytes) = serde_json::to_vec(&snapshot) {
                let _ = crate::storage::atomic_write(&self.path, &bytes);
            }
        }
        snapshot
    }
}

async fn ask_itunes_year(http: &Client, title: &str, artist: &str) -> Option<i32> {
    let term = format!("{} {}", title.trim(), artist.trim());
    if term.trim().is_empty() {
        return None;
    }
    let params = [("term", term.as_str()), ("media", "music"), ("entity", "song"), ("limit", "3")];
    let url = url::Url::parse_with_params("https://itunes.apple.com/search", &params).ok()?;
    let answer = http.get(url).header("User-Agent", "Mozilla/5.0").timeout(LOOKUP_TIMEOUT).send().await.ok()?;
    let body: Value = answer.error_for_status().ok()?.json().await.ok()?;
    let results = body.get("results")?.as_array()?;
    let first = results.first()?;
    let release = first.get("releaseDate")?.as_str()?;
    let year: i32 = release.get(..4)?.parse().ok()?;
    (1900..=2100).contains(&year).then_some(year)
}

// persistent artist genre cache shared by stats and genre recommendations
pub struct ArtistGenreCache {
    path: PathBuf,
    known: Mutex<Option<HashMap<String, String>>>,
}

impl ArtistGenreCache {
    pub fn open(path: PathBuf) -> Self {
        Self {
            path,
            known: Mutex::new(None),
        }
    }

    pub async fn load(&self) -> HashMap<String, String> {
        let mut guard = self.known.lock().await;
        self.ensure_loaded(&mut guard).clone()
    }

    // asks itunes about artists not yet known, in the order given, and returns everything known after
    pub async fn look_up(&self, http: &Client, artist_names: &[String]) -> HashMap<String, String> {
        let mut guard = self.known.lock().await;
        let current = self.ensure_loaded(&mut guard);
        let before = current.len();
        let mut asked = 0usize;
        for name in artist_names {
            let trimmed = name.trim();
            let key = trimmed.to_lowercase();
            if key.is_empty() || current.contains_key(&key) {
                continue;
            }
            if asked >= MAX_LOOKUPS_PER_CALL {
                break;
            }
            if asked > 0 {
                tokio::time::sleep(LOOKUP_GAP).await;
            }
            asked += 1;
            if let Some(genre) = ask_itunes(http, trimmed).await {
                current.insert(key, genre);
            }
        }
        let snapshot = current.clone();
        let changed = current.len() != before;
        drop(guard);
        if changed {
            if let Ok(bytes) = serde_json::to_vec(&snapshot) {
                let _ = crate::storage::atomic_write(&self.path, &bytes);
            }
        }
        snapshot
    }

    fn ensure_loaded<'a>(&self, guard: &'a mut Option<HashMap<String, String>>) -> &'a mut HashMap<String, String> {
        guard.get_or_insert_with(|| {
            fs::read(&self.path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<HashMap<String, String>>(&bytes).ok())
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, v)| !v.trim().is_empty())
                .collect()
        })
    }
}

// genre families, most specific first, so k-pop is tried before pop, latin before pop, alternative before rock and pop, and metal before rock
const FAMILIES: &[(&[&str], &[&str])] = &[
    (&["k-pop"], &["k-pop", "kpop"]),
    (&["j-pop", "anime"], &["j-pop", "jpop"]),
    (&["mandopop", "cantopop", "c-pop", "chinese"], &["mandopop", "cantopop"]),
    (&["hip-hop", "hip hop", "rap"], &["hip-hop", "hip hop", "hiphop", "rap"]),
    (&["r&b", "soul", "funk"], &["r&b", "soul"]),
    (&["electronic", "dance", "house", "techno", "trance", "edm", "dubstep"], &["dance", "electr", "elektr", "dansa", "électr", "eletr"]),
    (&["metal"], &["metal"]),
    (&["latin", "reggaeton", "salsa", "bachata"], &["latin"]),
    (&["alternative", "indie"], &["indie", "altern"]),
    (&["rock", "punk", "grunge"], &["rock"]),
    (&["jazz"], &["jazz"]),
    (&["classical", "opera"], &["classical", "klasik", "clásic", "classiq", "klassik", "clássic", "classic"]),
    (&["country", "americana"], &["country"]),
    (&["reggae", "dancehall", "caribbean"], &["reggae"]),
    (&["blues"], &["blues"]),
    (&["folk", "singer/songwriter", "acoustic"], &["folk", "akustik", "acoustic", "acústic"]),
    (&["christian", "gospel"], &["christian", "gospel", "kristen", "rohani", "cristian", "chrétien"]),
    (&["soundtrack"], &["soundtrack", "musical"]),
    (&["afro", "african", "amapiano"], &["afric", "afrika", "afro"]),
    (&["arabic"], &["arab"]),
    (&["bollywood", "indian", "hindi", "punjabi", "tamil"], &["india"]),
    (&["brazil", "mpb", "sertanejo", "samba", "bossa"], &["brazil", "brasil"]),
    (&["dangdut"], &["dangdut"]),
    (&["pop"], &["pop"]),
];

// artist name to its itunes genre, and a miss is remembered too so it isn't asked about again
#[derive(Default)]
pub(super) struct ArtistGenres {
    known: Mutex<HashMap<String, Option<String>>>,
}

impl ArtistGenres {
    // itunes' main genre for an artist, like hip-hop/rap, k-pop or alternative
    pub async fn lookup(&self, http: &Client, artist: &str) -> Option<String> {
        let name = artist.trim();
        let key = name.to_lowercase();
        if key.is_empty() {
            return None;
        }
        if let Some(known) = self.known.lock().await.get(&key) {
            return known.clone();
        }
        let genre = ask_itunes(http, name).await;
        let mut known = self.known.lock().await;
        if known.len() >= 256 {
            known.clear();
        }
        known.insert(key, genre.clone());
        genre
    }
}

// the same name if itunes has one, otherwise its top hit
async fn ask_itunes(http: &Client, name: &str) -> Option<String> {
    let params = [("term", name), ("media", "music"), ("entity", "musicArtist"), ("limit", "5")];
    let url = url::Url::parse_with_params("https://itunes.apple.com/search", &params).ok()?;
    let answer = http.get(url).header("User-Agent", "Mozilla/5.0").timeout(LOOKUP_TIMEOUT).send().await.ok()?;
    let body: Value = answer.error_for_status().ok()?.json().await.ok()?;
    let results = body.get("results")?.as_array()?;
    let wanted = name.to_lowercase();
    let artist_name = |r: &Value| r.get("artistName").and_then(Value::as_str).unwrap_or_default().trim().to_lowercase();
    let hit = results.iter().find(|r| artist_name(r) == wanted).or_else(|| results.first())?;
    let genre = hit.get("primaryGenreName")?.as_str()?.trim();
    (!genre.is_empty()).then(|| genre.to_string())
}

// the youtube tile an itunes genre belongs to, tiles come in the listener's language so they match on stems, an exact title first so pop never lands on k-pop
pub(super) fn matching_tile(itunes: &str, tiles: &[MoodItem]) -> Option<usize> {
    let genre = itunes.to_lowercase();
    let (_, youtube) = FAMILIES.iter().find(|(names, _)| names.iter().any(|n| genre.contains(n)))?;
    let titles: Vec<String> = tiles.iter().map(|t| t.title.trim().to_lowercase()).collect();
    titles.iter().position(|t| youtube.contains(&t.as_str())).or_else(|| titles.iter().position(|t| youtube.iter().any(|y| t.contains(y))))
}

// false for the grid's odd ones out, like decades or family
pub(super) fn is_genre(title: &str) -> bool {
    let t = title.to_lowercase();
    FAMILIES.iter().any(|(_, youtube)| youtube.iter().any(|y| t.contains(y)))
}

// how many tiles read as genres, to tell youtube's genres grid from its moods grid
pub(super) fn genre_score(tiles: &[MoodItem]) -> usize {
    tiles.iter().filter(|t| is_genre(&t.title)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(title: &str) -> MoodItem {
        MoodItem { title: title.into(), stripe_color: None, browse_id: title.into(), params: None }
    }

    #[test]
    fn pop_lands_on_pop_and_not_k_pop() {
        let tiles = [tile("K-Pop"), tile("Pop"), tile("Rock")];
        assert_eq!(matching_tile("Pop", &tiles), Some(1));
        assert_eq!(matching_tile("K-Pop", &tiles), Some(0));
        assert_eq!(matching_tile("Hard Rock", &tiles), Some(2));
        assert_eq!(matching_tile("Polka", &tiles), None);
    }

    #[test]
    fn odd_tiles_are_not_genres() {
        assert!(is_genre("Hip-Hop"));
        assert!(!is_genre("Decades"));
        assert!(!is_genre("Family"));
    }
}
