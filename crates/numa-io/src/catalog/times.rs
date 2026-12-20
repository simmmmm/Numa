use super::*;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetTime {
    pub seconds: i64,
    pub zone: Option<String>,
}

impl SetTime {

    pub fn text(time: Option<&SetTime>) -> String {
        match time {
            None => String::new(),
            Some(SetTime { seconds, zone: None }) => seconds.to_string(),
            Some(SetTime { seconds, zone: Some(zone) }) => format!("{seconds} {zone}"),
        }
    }

    pub fn parse(text: &str) -> Option<SetTime> {
        let mut words = text.split_whitespace();
        let seconds = words.next()?.parse().ok()?;
        Some(SetTime { seconds, zone: words.next().and_then(tidy_zone) })
    }
}

pub fn tidy_zone(text: &str) -> Option<String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("z") {
        return Some("+00:00".into());
    }
    let (sign, rest) = text.split_at_checked(1)?;
    if sign != "+" && sign != "-" {
        return None;
    }
    let (hours, minutes) = match rest.split_once(':') {
        Some((hours, minutes)) => (hours, minutes),
        None if rest.len() > 2 => rest.split_at(rest.len() - 2),
        None => (rest, "0"),
    };
    let (hours, minutes): (u32, u32) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours <= 14 && minutes < 60).then(|| format!("{sign}{hours:02}:{minutes:02}"))
}

fn asked_zone(zone: Option<&str>) -> Result<Option<Option<String>>, String> {
    match zone.map(str::trim) {
        None => Ok(None),
        Some("") => Ok(Some(None)),
        Some(text) => tidy_zone(text)
            .map(|zone| Some(Some(zone)))
            .ok_or_else(|| format!("“{text}” is not a time zone such as +09:00.")),
    }
}

impl Catalog {

    pub fn set_time(&self, photo_ids: &[i64], seconds: i64, zone: Option<&str>) -> Result<(), String> {
        let zone = asked_zone(zone)?;
        self.write_times(photo_ids, |_, now| {
            Some(SetTime { seconds, zone: zone.clone().unwrap_or_else(|| now.and_then(|now| now.zone)) })
        })
    }

    pub fn shift_time(&self, photo_ids: &[i64], seconds: i64, zone: Option<&str>) -> Result<(), String> {
        let zone = asked_zone(zone)?;
        self.write_times(photo_ids, |taken, now| {
            Some(SetTime {
                seconds: taken + seconds,
                zone: zone.clone().unwrap_or_else(|| now.and_then(|now| now.zone)),
            })
        })
    }

    pub fn reset_time(&self, photo_ids: &[i64]) -> Result<(), String> {
        self.write_times(photo_ids, |_, _| None)
    }

    pub fn times_of(&self, photo_ids: &[i64]) -> Result<Vec<Option<SetTime>>, String> {
        photo_ids.iter().map(|&id| self.time_of(id)).collect()
    }

    pub fn put_times(&self, photo_ids: &[i64], times: &[Option<SetTime>]) -> Result<(), String> {
        for (&id, time) in photo_ids.iter().zip(times) {
            self.write_times(&[id], |_, _| time.clone())?;
        }
        Ok(())
    }

    pub fn time_of(&self, photo_id: i64) -> Result<Option<SetTime>, String> {
        let (open, local) = self.photo(photo_id)?;
        open.conn
            .query_row("SELECT seconds, zone FROM times WHERE photo_id = ?1", [local], |row| {
                Ok(SetTime { seconds: row.get(0)?, zone: row.get(1)? })
            })
            .optional()
            .map_err(text)
    }

    pub fn times(&self, library_id: i64) -> Result<HashMap<i64, SetTime>, String> {
        let open = self.library(library_id)?;
        let mut statement = open.conn.prepare("SELECT photo_id, seconds, zone FROM times").map_err(text)?;
        let rows = statement
            .query_map([], |row| {
                Ok((global_id(library_id, row.get(0)?), SetTime { seconds: row.get(1)?, zone: row.get(2)? }))
            })
            .map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    fn write_times(
        &self,
        photo_ids: &[i64],
        new: impl Fn(i64, Option<SetTime>) -> Option<SetTime>,
    ) -> Result<(), String> {
        let mut by_library: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for &id in photo_ids {
            by_library.entry(split_id(id).0).or_default().push(id);
        }
        for ids in by_library.values() {
            let (open, _) = self.photo(ids[0])?;
            open.connected()?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for &id in ids {
                let local = split_id(id).1;
                let read = tx
                    .query_row(
                        "SELECT COALESCE(p.taken, p.mtime), t.seconds, t.zone FROM photos p LEFT JOIN times t ON t.photo_id = p.id WHERE p.id = ?1",
                        [local],
                        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, Option<String>>(2)?)),
                    )
                    .optional()
                    .map_err(text)?;
                let Some((taken, seconds, zone)) = read else { continue };
                match new(taken, seconds.map(|seconds| SetTime { seconds, zone })) {

                    Some(time) => tx.execute(
                        "INSERT INTO times (photo_id, seconds, zone, was) SELECT ?1, ?2, ?3, taken FROM photos WHERE id = ?1 \
                         ON CONFLICT(photo_id) DO UPDATE SET seconds = excluded.seconds, zone = excluded.zone \
                         WHERE seconds IS NOT excluded.seconds OR zone IS NOT excluded.zone",
                        params![local, time.seconds, time.zone],
                    ),
                    None => tx.execute("DELETE FROM times WHERE photo_id = ?1", [local]),
                }
                .map_err(text)?;
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(catalog: &Catalog, id: i64) -> Option<i64> {
        catalog.clock_of(id).and_then(|clock| clock.taken)
    }

    #[test]
    fn a_zone_is_written_as_exif_has_it() {
        assert_eq!(tidy_zone("+9").as_deref(), Some("+09:00"));
        assert_eq!(tidy_zone("-0530").as_deref(), Some("-05:30"));
        assert_eq!(tidy_zone("+09:00").as_deref(), Some("+09:00"));
        assert_eq!(tidy_zone("Z").as_deref(), Some("+00:00"));
        assert_eq!(tidy_zone("9"), None);
        assert_eq!(tidy_zone("+25:00"), None);
        let time = SetTime { seconds: 1_754_056_920, zone: Some("+09:00".into()) };
        assert_eq!(SetTime::parse(&SetTime::text(Some(&time))), Some(time));
        assert_eq!(SetTime::parse(&SetTime::text(None)), None);
    }

    #[test]
    fn a_set_time_survives_a_scan_and_a_clock_and_resets_to_the_files() {
        use crate::exif::Stamp;
        let root = std::env::temp_dir().join(format!("numa-test-times-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for name in ["a.jpg", "b.jpg"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let (fuji, sony) = ("FUJIFILM|X-T5|1", "SONY|ILCE-7M4|");
        let files = |mtime: i64| Scan {
            files: [("a.jpg", 1000, fuji), ("b.jpg", 1060, sony)]
                .into_iter()
                .map(|(name, taken, camera)| {
                    (root.join(name), mtime, Stamp { taken: Some(taken), camera: camera.into() })
                })
                .collect(),
            complete: false,
            ..Scan::default()
        };
        catalog.apply_scan(&library, &files(1)).unwrap();
        let id = |name: &str| {
            catalog
                .photos(library.id, &Filter::default())
                .unwrap()
                .into_iter()
                .find(|photo| photo.path.ends_with(name))
                .unwrap()
                .id
        };
        let (a, b) = (id("a.jpg"), id("b.jpg"));

        catalog.set_time(&[a], 1_754_056_920, Some("+9")).unwrap();
        assert_eq!(taken(&catalog, a), Some(1_754_056_920));
        assert_eq!(catalog.time_of(a).unwrap(), Some(SetTime { seconds: 1_754_056_920, zone: Some("+09:00".into()) }));
        assert!(catalog.set_time(&[a], 1, Some("nine")).is_err());
        let order: Vec<i64> =
            catalog.photos(library.id, &Filter::default()).unwrap().iter().map(|photo| photo.id).collect();
        assert_eq!(order.first(), Some(&b), "the grid orders by the time set");

        catalog.set_clock(library.id, fuji, Some(Clock { seconds: 600, applied: true })).unwrap();
        assert_eq!(taken(&catalog, a), Some(1_754_056_920), "a clock keeps it");
        catalog.apply_scan(&library, &files(2)).unwrap();
        assert_eq!(taken(&catalog, a), Some(1_754_056_920), "a scan keeps it");

        catalog.shift_time(&[a, b], -3600, None).unwrap();
        assert_eq!((taken(&catalog, a), taken(&catalog, b)), (Some(1_754_053_320), Some(1060 - 3600)));
        assert_eq!(catalog.time_of(a).unwrap().unwrap().zone.as_deref(), Some("+09:00"));
        assert_eq!(catalog.time_of(b).unwrap().unwrap().zone, None);

        let before = catalog.times_of(&[a, b]).unwrap();
        catalog.reset_time(&[a, b]).unwrap();
        assert_eq!(
            (taken(&catalog, a), taken(&catalog, b)),
            (Some(1600), Some(1060)),
            "the file's time with its camera's clock"
        );
        assert!(catalog.times(library.id).unwrap().is_empty());
        catalog.put_times(&[a, b], &before).unwrap();
        assert_eq!((taken(&catalog, a), taken(&catalog, b)), (Some(1_754_053_320), Some(1060 - 3600)));

        let (open, local) = catalog.photo(a).unwrap();
        open.conn.execute("UPDATE photos SET taken = camera_time WHERE id = ?1", [local]).unwrap();
        assert_eq!(taken(&catalog, a), Some(1_754_053_320), "kept over an older build's write");

        catalog.reset_time(&[a]).unwrap();
        open.conn.execute("UPDATE photos SET camera_time = NULL, taken = 5000 WHERE id = ?1", [local]).unwrap();
        catalog.shift_time(&[a], 60, None).unwrap();
        catalog.shift_time(&[a], 60, None).unwrap();
        assert_eq!(taken(&catalog, a), Some(5120));
        catalog.reset_time(&[a]).unwrap();
        assert_eq!(taken(&catalog, a), Some(5000), "the time before the first, not the last");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
