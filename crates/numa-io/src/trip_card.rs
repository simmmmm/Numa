use image::{imageops, Rgb, RgbImage};

use crate::catalog::{Flag, Photo};
use crate::glyphs::{line, EDGE, PER_PIXEL};

pub const WIDTH: u32 = 1080;
pub const HEIGHT: u32 = 1350;

pub const MOST: usize = 5;
pub const FEWEST: usize = 3;

const GAP: u32 = 8;

const FOOT: u32 = 1100;
const COVER: u32 = 760;
const MARGIN: u32 = 64;
const ROUTE: u32 = 184;

const GROUND: Rgb<u8> = Rgb([0x14, 0x14, 0x14]);
const INK: Rgb<u8> = Rgb([0xff, 0xff, 0xff]);
const LABEL: Rgb<u8> = Rgb([0x8d, 0x8d, 0x8d]);

#[derive(Debug, Default, Clone)]
pub struct Card {
    pub name: String,
    pub dates: String,
    pub pictures: Vec<RgbImage>,
    pub route: Vec<(f64, f64)>,
}

pub fn picks(photos: &[&Photo]) -> Vec<i64> {
    let Some(cover) = crate::album_page::cover(photos.iter().copied()) else { return Vec::new() };
    let mut ranked: Vec<&Photo> =
        photos.iter().copied().filter(|photo| photo.flag != Flag::Rejected && photo.id != cover.id).collect();
    ranked.sort_by_key(|photo| std::cmp::Reverse(crate::folder_card::rank_of(photo)));
    let mut chosen: Vec<&Photo> = Vec::new();
    for photo in ranked {
        if chosen.len() + 1 >= MOST {
            break;
        }
        let same_moment = |other: &&Photo| {
            photo.burst.is_some() && other.burst == photo.burst || photo.taken.is_some() && other.taken == photo.taken
        };
        if !chosen.iter().any(same_moment) && !same_moment(&cover) {
            chosen.push(photo);
        }
    }
    chosen.sort_by_key(|photo| photo.taken.unwrap_or(photo.mtime));
    std::iter::once(cover.id).chain(chosen.iter().map(|photo| photo.id)).collect()
}

pub const OFFERED: usize = 12;

#[derive(Debug, Clone, Default)]
pub struct Of {

    pub offered: Vec<i64>,
    pub picked: usize,

    pub dates: String,

    pub route: Vec<(f64, f64)>,
}

pub fn of(
    photos: &[Photo],
    chapters: &[crate::catalog::AlbumChapter],
    layout: &crate::album_page::Layout,
    positions: &std::collections::HashMap<i64, (f64, f64)>,
    day: Option<(Option<&str>, i64)>,
) -> Of {
    let by_id: std::collections::HashMap<i64, &Photo> = photos.iter().map(|photo| (photo.id, photo)).collect();
    let (chosen, route, dates): (Vec<&Photo>, Vec<(f64, f64)>, Option<String>) = match day {
        None => (
            photos.iter().filter(|photo| !crate::video::is_video(&photo.path)).collect(),
            chapters
                .iter()
                .filter_map(|chapter| chapter.place.as_ref().map(|place| (place.latitude, place.longitude)))
                .collect(),
            None,
        ),
        Some((chapter, day)) => {
            let laid = match chapter {
                Some(key) => chapters
                    .iter()
                    .zip(&layout.chapters)
                    .find(|(have, _)| have.key == key)
                    .and_then(|(_, laid)| laid.by_day.iter().find(|one| one.day == day)),
                None => layout.days.iter().find(|one| one.day == day),
            };
            let chosen: Vec<&Photo> = laid
                .map(|one| {
                    one.shown
                        .iter()
                        .filter_map(|id| by_id.get(id).copied())
                        .filter(|photo| !crate::video::is_video(&photo.path))
                        .collect()
                })
                .unwrap_or_default();

            let track = crate::album_page::track(
                chosen
                    .iter()
                    .enumerate()
                    .filter_map(|(at, photo)| positions.get(&photo.id).map(|&(lat, lon)| (at as i64, lat, lon)))
                    .collect(),
            );
            let with_year = crate::folder_card::dates(day * 86_400, day * 86_400, None);
            let named =
                format!("{} {}", crate::album_export::day_name(day), with_year.rsplit(' ').next().unwrap_or_default());
            (chosen, track.into_iter().map(|[lat, lon]| (lat, lon)).collect(), Some(named))
        }
    };

    let planned = chapters.iter().filter_map(|chapter| chapter.days);
    let span = planned.clone().map(|(first, _)| first).min().zip(planned.map(|(_, last)| last).max()).or_else(|| {
        layout.first.zip(layout.last).map(|(first, last)| (first.div_euclid(86_400), last.div_euclid(86_400)))
    });
    let dates = dates.or_else(|| span.map(|(first, last)| days(first, last))).unwrap_or_default();
    let count = crate::folder_card::count(chosen.len(), "photo", "photos");
    let dates = if dates.is_empty() { count } else { format!("{dates} · {count}") };
    let picked = picks(&chosen);
    let mut rest: Vec<&Photo> =
        chosen.iter().copied().filter(|photo| !picked.contains(&photo.id) && photo.flag != Flag::Rejected).collect();
    rest.sort_by_key(|photo| std::cmp::Reverse(crate::folder_card::rank_of(photo)));
    let offered =
        picked.iter().copied().chain(rest.iter().map(|photo| photo.id)).take(OFFERED.max(picked.len())).collect();
    Of { offered, picked: picked.len(), dates, route }
}

pub fn days(first: i64, last: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y1, m1, d1) = crate::import::civil(first * 86_400);
    let (y2, m2, d2) = crate::import::civil(last * 86_400);
    let month = |m: u32| MONTHS[(m as usize).clamp(1, 12) - 1];
    if y1 != y2 {
        return format!("{d1} {} {y1} – {d2} {} {y2}", month(m1), month(m2));
    }
    match (first == last, m1 == m2) {
        (true, _) => format!("{d1} {} {y2}", month(m1)),
        (false, true) => format!("{d1}–{d2} {} {y2}", month(m1)),
        (false, false) => format!("{d1} {} – {d2} {} {y2}", month(m1), month(m2)),
    }
}

pub fn render(card: &Card) -> RgbImage {
    let mut out = RgbImage::from_pixel(WIDTH, HEIGHT, GROUND);
    let mut pictures = card.pictures.iter();
    let rest = card.pictures.len().saturating_sub(1) as u32;
    if let Some(cover) = pictures.next() {
        let tall = if rest == 0 { FOOT } else { COVER };
        imageops::replace(&mut out, &filled(cover, WIDTH, tall), 0, 0);
    }
    if rest > 0 {
        let width = (WIDTH - GAP * (rest - 1)) / rest;
        for (at, picture) in pictures.enumerate() {
            let x = at as u32 * (width + GAP);

            let width = if at as u32 + 1 == rest { WIDTH - x } else { width };
            imageops::replace(&mut out, &filled(picture, width, FOOT - COVER - GAP), x as i64, (COVER + GAP) as i64);
        }
    }
    let route = card.route.len() >= 2;
    let room = WIDTH - 2 * MARGIN - if route { ROUTE + 48 } else { 0 };
    text(&mut out, &card.name, MARGIN, FOOT + 116, 60.0, INK, room);
    text(&mut out, &card.dates, MARGIN, FOOT + 176, 32.0, LABEL, room);
    if route {
        draw_route(&mut out, &card.route, WIDTH - MARGIN - ROUTE, FOOT + (HEIGHT - FOOT - ROUTE) / 2, ROUTE);
    }
    out
}

pub fn png(card: &Card) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    render(card)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .map_err(|err| err.to_string())?;
    Ok(bytes)
}

#[derive(Debug, Clone)]
pub struct Shot {
    pub path: std::path::PathBuf,
    pub mtime: i64,
    pub edits: Option<String>,
}

pub fn make(name: &str, dates: &str, shots: &[Shot], route: &[(f64, f64)]) -> Result<Vec<u8>, String> {
    let pictures = shots
        .iter()
        .enumerate()
        .filter_map(|(at, shot)| {
            let edge = if at == 0 { 1536 } else { 1024 };
            let edits = crate::thumbs::developed(&shot.path, shot.edits.clone());
            crate::thumbs::load(&shot.path, shot.mtime, edge, edits.as_deref()).ok()
        })
        .collect();
    png(&Card { name: name.to_string(), dates: dates.to_string(), pictures, route: route.to_vec() })
}

fn filled(picture: &RgbImage, width: u32, height: u32) -> RgbImage {
    let (w, h) = picture.dimensions();
    if w == 0 || h == 0 {
        return RgbImage::from_pixel(width, height, GROUND);
    }
    let scale = (width as f64 / w as f64).max(height as f64 / h as f64);
    let (cut_w, cut_h) =
        (((width as f64 / scale).round() as u32).clamp(1, w), ((height as f64 / scale).round() as u32).clamp(1, h));
    let cut = imageops::crop_imm(picture, (w - cut_w) / 2, (h - cut_h) / 2, cut_w, cut_h).to_image();
    imageops::resize(&cut, width, height, imageops::FilterType::CatmullRom)
}

fn text(out: &mut RgbImage, text: &str, x: u32, baseline: u32, em: f32, colour: Rgb<u8>, room: u32) {
    let scale = em / 24.0;
    let mut said: Vec<char> = text.trim().chars().collect();
    let mut shown = text.trim().to_string();

    while !said.is_empty() && (line(&shown).1 as f32 - 16.0) * scale > room as f32 {
        said.pop();
        shown = format!("{}…", said.iter().collect::<String>().trim_end());
    }
    let (field, width, height) = line(&shown);
    if width == 0 || height == 0 {
        return;
    }
    let ascent = crate::glyphs::baseline(&shown) as f32;
    let soft = PER_PIXEL / scale * 0.5;
    let (left, top) = (x as f32 - 8.0 * scale, baseline as f32 - ascent * scale);
    let (cols, rows) = ((width as f32 * scale).ceil() as i64, (height as f32 * scale).ceil() as i64);
    for row in 0..rows {
        for col in 0..cols {
            let (px, py) = (left as i64 + col, top as i64 + row);
            if px < 0 || py < 0 || px >= out.width() as i64 || py >= out.height() as i64 {
                continue;
            }
            let (u, v) = (col as f32 / scale, row as f32 / scale);
            let (fx, fy) = (u as usize, v as usize);
            if fx + 1 >= width || fy + 1 >= height {
                continue;
            }
            let (dx, dy) = (u - fx as f32, v - fy as f32);
            let at = |x: usize, y: usize| field[y * width + x] as f32;
            let value = (at(fx, fy) * (1.0 - dx) + at(fx + 1, fy) * dx) * (1.0 - dy)
                + (at(fx, fy + 1) * (1.0 - dx) + at(fx + 1, fy + 1) * dx) * dy;
            let cover = ((value - EDGE + soft) / (2.0 * soft)).clamp(0.0, 1.0);
            if cover > 0.0 {
                blend(out.get_pixel_mut(px as u32, py as u32), colour, cover);
            }
        }
    }
}

fn blend(pixel: &mut Rgb<u8>, colour: Rgb<u8>, amount: f32) {
    for (channel, to) in pixel.0.iter_mut().zip(colour.0) {
        *channel = (*channel as f32 * (1.0 - amount) + to as f32 * amount).round() as u8;
    }
}

fn draw_route(out: &mut RgbImage, route: &[(f64, f64)], x: u32, y: u32, side: u32) {
    let projected: Vec<(f64, f64)> = route
        .iter()
        .map(|&(latitude, longitude)| {
            let latitude = latitude.clamp(-85.0, 85.0).to_radians();
            (
                longitude / 360.0,
                -(std::f64::consts::FRAC_PI_4 + latitude / 2.0).tan().ln() / (2.0 * std::f64::consts::PI),
            )
        })
        .collect();
    let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for &(px, py) in &projected {
        (lo.0, lo.1, hi.0, hi.1) = (lo.0.min(px), lo.1.min(py), hi.0.max(px), hi.1.max(py));
    }
    let dot = 7.0;
    let inner = side as f64 - 2.0 * dot;
    let span = (hi.0 - lo.0).max(hi.1 - lo.1).max(1e-9);
    let (off_x, off_y) = ((inner - (hi.0 - lo.0) / span * inner) / 2.0, (inner - (hi.1 - lo.1) / span * inner) / 2.0);
    let points: Vec<(f64, f64)> = projected
        .iter()
        .map(|&(px, py)| {
            (x as f64 + dot + off_x + (px - lo.0) / span * inner, y as f64 + dot + off_y + (py - lo.1) / span * inner)
        })
        .collect();
    let half = 2.5;
    for py in y..(y + side).min(out.height()) {
        for px in x..(x + side).min(out.width()) {
            let (cx, cy) = (px as f64 + 0.5, py as f64 + 0.5);
            let near_line =
                points.windows(2).map(|pair| to_segment((cx, cy), pair[0], pair[1])).fold(f64::MAX, f64::min);
            let near_dot =
                points.iter().map(|&(dx, dy)| ((cx - dx).powi(2) + (cy - dy).powi(2)).sqrt()).fold(f64::MAX, f64::min);
            let cover = (half - near_line + 0.5).clamp(0.0, 1.0).max((dot - near_dot + 0.5).clamp(0.0, 1.0));
            if cover > 0.0 {
                blend(out.get_pixel_mut(px, py), INK, cover as f32);
            }
        }
    }
}

fn to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let along = if dx == 0.0 && dy == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0)
    };
    ((p.0 - a.0 - along * dx).powi(2) + (p.1 - a.1 - along * dy).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(id: i64, rating: u8, taken: i64) -> Photo {
        Photo {
            id,
            path: format!("/p/{id}.jpg").into(),
            mtime: 0,
            taken: Some(taken),
            rating,
            flag: Flag::None,
            label: crate::catalog::Label::None,
            sharpness: None,
            blown: None,
            best_of_burst: false,
            burst: None,
            echo: None,
            exposure: None,
            focal35: None,
            raw_clipped: None,
            raw_dark: None,
            eyes_closed: None,
            faces: None,
            face_sharpness: None,
            brightness: None,
            contrast: None,
            suggested: None,
            edited: false,
            aspect: None,
        }
    }

    #[test]
    fn the_cover_comes_first_then_the_best_in_time_order() {
        let photos = [
            photo(1, 1, 10),
            photo(2, 5, 20),
            photo(3, 4, 30),
            photo(4, 0, 40),
            photo(5, 3, 50),
            photo(6, 4, 5),
            photo(7, 2, 60),
        ];
        let all: Vec<&Photo> = photos.iter().collect();
        let picked = picks(&all);
        assert_eq!(picked[0], 2, "five stars is the cover");
        assert_eq!(picked.len(), MOST);
        assert_eq!(&picked[1..], &[6, 3, 5, 7], "then the four best, oldest first");
    }

    #[test]
    fn days_are_written_as_the_page_writes_them() {

        assert_eq!(days(20708, 20713), "12–17 Sep 2026");
        assert_eq!(days(20724, 20729), "28 Sep – 3 Oct 2026");
        assert_eq!(days(20817, 20820), "30 Dec 2026 – 2 Jan 2027");
    }

    #[test]
    fn a_reject_and_a_second_frame_of_a_burst_are_left_out() {
        let mut photos = [photo(1, 5, 10), photo(2, 4, 20), photo(3, 4, 30), photo(4, 5, 40)];
        photos[1].burst = Some(9);
        photos[2].burst = Some(9);
        photos[3].flag = Flag::Rejected;
        let all: Vec<&Photo> = photos.iter().collect();
        assert_eq!(picks(&all), vec![1, 2]);
    }

    #[test]
    fn the_card_is_four_by_five_with_or_without_a_route() {
        let grey = RgbImage::from_pixel(300, 200, Rgb([120, 120, 120]));
        let mut card = Card {
            name: "Coast of Portugal".into(),
            dates: "3 – 9 May 2026".into(),
            pictures: vec![grey.clone(), grey.clone(), grey],
            route: vec![],
        };
        let plain = render(&card);
        assert_eq!(plain.dimensions(), (WIDTH, HEIGHT));
        card.route = vec![(38.72, -9.14), (37.02, -7.93), (41.15, -8.61)];
        let routed = render(&card);
        let white = |picture: &RgbImage| picture.pixels().filter(|pixel| pixel.0 == [255, 255, 255]).count();
        assert!(white(&routed) > white(&plain) + 200, "the route is drawn in white");
        assert!(white(&plain) > 500, "the name is written");
        assert!(png(&card).unwrap().starts_with(b"\x89PNG"));
    }

    #[test]
    fn a_long_name_is_cut_and_nothing_is_drawn_past_the_margin() {
        let card = Card {
            name: "A very long name for a trip that goes on and on along the whole coast".into(),
            dates: String::new(),
            pictures: vec![],
            route: vec![],
        };
        let drawn = render(&card);
        for y in FOOT..HEIGHT {
            for x in WIDTH - MARGIN + 4..WIDTH {
                assert_eq!(drawn.get_pixel(x, y), &GROUND);
            }
        }
    }
}
