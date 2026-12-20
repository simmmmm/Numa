use image::{GrayImage, RgbImage};
use numa::core::mask::Alpha;
use numa::{cull, io, render};
use std::path::{Path, PathBuf};

fn photo(dir: &Path, name: &str) -> RgbImage {
    image::open(dir.join(name)).unwrap_or_else(|err| panic!("{name}: {err}")).to_rgb8()
}

fn save(alpha: &Alpha, out: &Path, name: &str) {
    let grey: Vec<u8> = alpha.data.iter().map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
    GrayImage::from_raw(alpha.width as u32, alpha.height as u32, grey).unwrap().save(out.join(name)).unwrap();
}

fn centre(alpha: &Alpha) -> [f32; 2] {
    let (mut x, mut y, mut sum) = (0.0, 0.0, 0.0);
    for (index, value) in alpha.data.iter().enumerate() {
        x += value * (index % alpha.width) as f32;
        y += value * (index / alpha.width) as f32;
        sum += value;
    }
    [x / sum / alpha.width as f32, y / sum / alpha.height as f32]
}

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let (dir, out) = (&args[0], &args[1]);
    std::fs::create_dir_all(out).unwrap();
    let mut said = serde_json::Map::new();

    let landscape = photo(dir, "travel0.jpg");
    let found = render::segment::of(&landscape).expect("segmentation model");
    let mut groups = Vec::new();
    for group in found.found() {
        let file = format!("sky-{}.png", group.name.to_lowercase());
        save(&found.alpha(&group.classes), out, &file);
        groups.push(serde_json::json!({ "name": group.name, "file": file, "share": group.share }));
    }
    said.insert("sky".into(), groups.into());

    for (key, name) in [("subject", "wildlife10.jpg"), ("hair", "portrait22.jpg")] {
        let image = photo(dir, name);
        let alpha =
            render::matte::subject(&image, image.width() as usize, image.height() as usize).expect("matting model");
        save(&alpha, out, &format!("{key}.png"));
    }

    let heron = photo(dir, "wildlife3.jpg");
    let whole = render::matte::subject(&heron, heron.width() as usize, heron.height() as usize).expect("matting model");
    let [u, v] = centre(&whole);
    let embedding = render::sam::encode(&heron).expect("select model");
    let picked = embedding.at(u, v).expect("a mask at the click");
    save(&picked, out, "select.png");
    said.insert("select".into(), serde_json::json!({ "click": [u, v] }));

    let mut faces_said = serde_json::Map::new();
    for name in ["portrait22.jpg", "closed-eyes.jpg"] {
        let image = photo(dir, name);
        let faces = cull::faces::detect(&image).expect("face model");

        let narrowest = faces.iter().map(|face| face.width).fold(f32::MAX, f32::min);
        let scale = (260.0 / narrowest).max(1.0);
        let (w, h) = ((image.width() as f32 * scale) as u32, (image.height() as f32 * scale) as u32);
        let large = image::imageops::resize(&image, w, h, image::imageops::FilterType::Lanczos3);
        let list: Vec<_> = faces
            .iter()
            .map(|face| {
                let closed = cull::eyes::closed(&large, face, scale);
                serde_json::json!({ "box": [face.x, face.y, face.width, face.height], "score": face.score, "closed": closed })
            })
            .collect();
        faces_said.insert(name.into(), list.into());
    }
    said.insert("faces".into(), faces_said.into());

    let mut animals = serde_json::Map::new();
    {
        let name = "wildlife4.jpg";
        let image = photo(dir, name);
        let found = render::segment::of(&image).expect("segmentation model");
        let guess = render::classify::animal(&found);
        if let Some(group) = found.found().into_iter().find(|group| group.name == "Animal") {
            save(&found.alpha(&group.classes), out, &format!("animal-{}.png", name.trim_end_matches(".jpg")));
        }
        animals.insert(
            name.into(),
            guess.map(|guess| serde_json::json!([guess.name, guess.confidence])).unwrap_or_default(),
        );
    }
    said.insert("animals".into(), animals.into());

    let mut people = serde_json::Map::new();
    for name in ["sports10.jpg"] {
        let image = photo(dir, name);
        let boxes: Vec<_> = render::distractions::objects(&image)
            .expect("people model")
            .into_iter()
            .filter(|(class, _)| *class == 0)
            .map(|(_, box_)| box_.to_vec())
            .collect();

        let mut sized = boxes.clone();
        sized.sort_by(|a, b| ((a[2] - a[0]) * (a[3] - a[1])).total_cmp(&((b[2] - b[0]) * (b[3] - b[1]))));
        let middle = &sized[sized.len() / 2];
        let pad = 0.08 * (middle[3] - middle[1]);
        let (left, top) = ((middle[0] - pad).max(0.0) as u32, (middle[1] - pad).max(0.0) as u32);
        let right = ((middle[2] + pad) as u32).min(image.width());
        let bottom = ((middle[3] + pad) as u32).min(image.height());
        let cut = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
        let alpha = render::matte::subject(&cut, cut.width() as usize, cut.height() as usize).expect("matting model");
        let mut walker = image::RgbaImage::new(cut.width(), cut.height());
        for (x, y, pixel) in walker.enumerate_pixels_mut() {
            let [r, g, b] = cut.get_pixel(x, y).0;
            let a = alpha.data[(y * cut.width() + x) as usize].clamp(0.0, 1.0);
            *pixel = image::Rgba([r, g, b, (a * 255.0).round() as u8]);
        }
        walker.save(out.join("walker.png")).unwrap();
        people.insert(name.into(), boxes.into());
    }
    said.insert("people".into(), people.into());

    let pelican = photo(dir, "wildlife0.jpg");
    let (w, h) = (pelican.width(), pelican.height());

    let (x, y) = ((w as f32 * 0.58) as u32 - 120, ((h as f32 * 0.2) as u32).saturating_sub(80));
    let crop = image::imageops::crop_imm(&pelican, x, y, 240, 160).to_image();
    crop.save(out.join("enlarge-before.png")).unwrap();
    let doubled = io::upscale::double(&crop, |_, _| true).expect("enlarge model").expect("not stopped");
    doubled.save(out.join("enlarge-after.png")).unwrap();

    std::fs::write(out.join("said.json"), serde_json::to_string_pretty(&said).unwrap()).unwrap();
    println!("{}", out.join("said.json").display());
}
