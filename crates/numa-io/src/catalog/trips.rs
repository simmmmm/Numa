use std::collections::{HashMap, HashSet};

use super::album_page::{when, Memo, PageAsked};
use super::{library_of, AlbumKind, Catalog, ChapterPlace, Filter, Photo};
use crate::chapters::Shot;
use crate::trip_plan::{candidates, propose, Proposal};

pub struct Proposing {
    pub proposal: Proposal,
    pub unread: Vec<Photo>,
}

pub struct Giving {
    pub photos: Vec<Photo>,
    pub unread: Vec<Photo>,
}

impl Catalog {

    pub fn photos_with_ids(&self, ids: &[i64]) -> Result<Vec<Photo>, String> {
        let wanted: HashSet<i64> = ids.iter().copied().collect();
        let mut libraries: Vec<i64> = ids.iter().map(|&id| library_of(id)).collect();
        libraries.sort_unstable();
        libraries.dedup();
        let mut photos = Vec::new();
        for library in libraries {
            photos.extend(
                self.photos(library, &Filter::default())?.into_iter().filter(|photo| wanted.contains(&photo.id)),
            );
        }
        photos.sort_by_key(|photo| (when(photo), photo.id));
        Ok(photos)
    }

    pub fn propose_trip(&self, photos: &[Photo]) -> Result<Proposing, String> {
        let ids: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
        let captions = self.captions_of(&ids)?;
        let (mut memo, mut unread) = (Memo::new(), HashSet::new());
        let shots = self.shots(photos, &captions, &mut memo, &mut unread)?;
        let unread = photos.iter().filter(|photo| unread.contains(&photo.id)).cloned().collect();
        Ok(Proposing { proposal: propose(&shots), unread })
    }

    pub fn make_trip(&self, name: &str, proposal: &Proposal) -> Result<String, String> {
        let taken: HashSet<String> = self.albums()?.into_iter().map(|(_, name)| name.to_lowercase()).collect();
        let name = match name.trim() {
            "" => proposal.name.clone(),
            name => name.to_string(),
        };
        let free = (1..)
            .map(|n| if n == 1 { name.clone() } else { format!("{name} {n}") })
            .find(|name| !taken.contains(&name.to_lowercase()))
            .unwrap_or(name);
        let key = self.create_album(&free).map_err(String::from)?;
        let made = (|| -> Result<(), String> {
            self.set_album_kind(&key, AlbumKind::Trip)?;
            let all: Vec<i64> = proposal.chapters.iter().flat_map(|chapter| chapter.ids.iter().copied()).collect();
            self.set_in_album(&key, &all, true)?;
            for chapter in &proposal.chapters {
                let place = chapter.place.as_ref().map(|town| ChapterPlace {
                    name: town.name.clone(),
                    latitude: town.latitude,
                    longitude: town.longitude,
                });
                let name = if chapter.name.trim().is_empty() {
                    crate::trip_plan::days_named(chapter.first_day, chapter.last_day, false)
                } else {
                    chapter.name.trim().to_string()
                };
                let made = self.add_chapter(&key, &name, place, Some((chapter.first_day, chapter.last_day)))?;
                self.put_in_chapter(&key, Some(&made.key), &chapter.ids)?;
            }
            Ok(())
        })();

        if let Err(err) = made {
            let _ = self.delete_album(&key);
            return Err(err);
        }
        Ok(key)
    }

    pub fn candidates_for(&self, album: &str, chapter: Option<&str>, day: Option<i64>) -> Result<Giving, String> {
        let chapter = match chapter {
            Some(key) => {
                Some(self.chapter(key)?.filter(|chapter| chapter.album == album).ok_or("There is no such chapter.")?)
            }
            None => None,
        };
        let inside = self.album_photos(album, &PageAsked::default())?;
        let chapter_of = self.chapter_of(album)?;
        let keys: HashSet<String> = self.chapters(album)?.into_iter().map(|chapter| chapter.key).collect();
        let span = inside.iter().map(when).min().zip(inside.iter().map(when).max());
        let loose = inside.iter().filter(|photo| chapter_of.get(&photo.id).is_none_or(|key| !keys.contains(key)));
        let outside = self.outside_album(&inside.iter().map(|photo| photo.id).collect())?;

        let pool: Vec<Photo> = match chapter {
            Some(_) => loose.cloned().chain(outside).collect(),
            None => outside,
        };
        let (mut memo, mut unread) = (Memo::new(), HashSet::new());
        let shots: Vec<Shot> = self.shots(&pool, &HashMap::new(), &mut memo, &mut unread)?;
        let refs: Vec<&Shot> = shots.iter().collect();
        let mut ids = candidates(chapter.as_ref(), day, &refs, span);
        let mut pool = pool;

        if let (true, Some(day)) = (ids.is_empty(), day) {
            let album = crate::album_page::as_placed(
                &self.shots(&inside, &HashMap::new(), &mut memo, &mut HashSet::new())?,
                &self.album_times(album)?,
            );
            let mine = chapter.as_ref().map(|chapter| chapter.key.as_str());
            ids = crate::trip_plan::nearest_first(day, &album, |id| {
                chapter_of.get(&id).map(String::as_str).filter(|key| keys.contains(*key)) == mine
            });
            pool.extend(inside.iter().cloned());
        }
        let by_id: HashMap<i64, &Photo> = pool.iter().map(|photo| (photo.id, photo)).collect();
        let photos: Vec<Photo> = ids.iter().filter_map(|id| by_id.get(id).map(|photo| (*photo).clone())).collect();
        let photos = if day.is_some() { crate::album_page::best_of_day_first(photos, |photo| photo) } else { photos };
        Ok(Giving { photos, unread: pool.iter().filter(|photo| unread.contains(&photo.id)).cloned().collect() })
    }
}

#[cfg(test)]
mod tests;
