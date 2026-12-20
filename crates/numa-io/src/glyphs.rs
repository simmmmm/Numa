pub const FONTS: [(&str, &[u8]); 7] = [
    ("0-255.pbf", include_bytes!("../../../data/map/fonts/0-255.pbf")),
    ("256-511.pbf", include_bytes!("../../../data/map/fonts/256-511.pbf")),
    ("512-767.pbf", include_bytes!("../../../data/map/fonts/512-767.pbf")),
    ("768-1023.pbf", include_bytes!("../../../data/map/fonts/768-1023.pbf")),
    ("1024-1279.pbf", include_bytes!("../../../data/map/fonts/1024-1279.pbf")),
    ("7680-7935.pbf", include_bytes!("../../../data/map/fonts/7680-7935.pbf")),
    ("8192-8447.pbf", include_bytes!("../../../data/map/fonts/8192-8447.pbf")),
];

struct Glyph {
    bitmap: Vec<u8>,
    width: i32,
    height: i32,
    left: i32,
    top: i32,
    advance: i32,
}

const BORDER: i32 = 3;

pub const EDGE: f32 = 191.25;
pub const PER_PIXEL: f32 = 255.0 / 8.0;

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn fields(bytes: &[u8]) -> Vec<(u64, Result<u64, &[u8]>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let Some(key) = varint(bytes, &mut at) else { break };
        let value = match key & 7 {
            0 => match varint(bytes, &mut at) {
                Some(value) => Ok(value),
                None => break,
            },
            2 => {
                let Some(length) = varint(bytes, &mut at) else { break };
                let end = at + length as usize;
                let Some(inside) = bytes.get(at..end) else { break };
                at = end;
                Err(inside)
            }
            _ => break,
        };
        found.push((key >> 3, value));
    }
    found
}

fn glyphs() -> &'static std::collections::HashMap<char, Glyph> {
    static GLYPHS: std::sync::OnceLock<std::collections::HashMap<char, Glyph>> = std::sync::OnceLock::new();
    GLYPHS.get_or_init(|| {
        let mut glyphs = std::collections::HashMap::new();
        for (_, file) in FONTS {
            for stack in
                fields(file).into_iter().filter_map(|(field, value)| (field == 1).then_some(value.err()).flatten())
            {
                for one in
                    fields(stack).into_iter().filter_map(|(field, value)| (field == 3).then_some(value.err()).flatten())
                {
                    let (mut id, mut glyph) =
                        (0, Glyph { bitmap: Vec::new(), width: 0, height: 0, left: 0, top: 0, advance: 0 });
                    let zigzag = |value: u64| ((value >> 1) as i64 ^ -((value & 1) as i64)) as i32;
                    for (field, value) in fields(one) {
                        match (field, value) {
                            (1, Ok(value)) => id = value as u32,
                            (2, Err(bitmap)) => glyph.bitmap = bitmap.to_vec(),
                            (3, Ok(value)) => glyph.width = value as i32,
                            (4, Ok(value)) => glyph.height = value as i32,
                            (5, Ok(value)) => glyph.left = zigzag(value),
                            (6, Ok(value)) => glyph.top = zigzag(value),
                            (7, Ok(value)) => glyph.advance = value as i32,
                            _ => {}
                        }
                    }
                    if let Some(c) = char::from_u32(id) {
                        glyphs.insert(c, glyph);
                    }
                }
            }
        }
        glyphs
    })
}

pub fn line(text: &str) -> (Vec<u8>, usize, usize) {
    let glyphs = glyphs();
    let pad = 8;
    let placed: Vec<(&Glyph, i32)> = text
        .chars()
        .filter_map(|c| glyphs.get(&c))
        .scan(0, |pen, glyph| {
            let at = *pen;
            *pen += glyph.advance;
            Some((glyph, at))
        })
        .collect();
    let width = placed.last().map_or(0, |(glyph, at)| at + glyph.advance) + 2 * pad;

    let high = placed.iter().map(|(glyph, _)| glyph.top + BORDER).max().unwrap_or(0);
    let low = placed.iter().map(|(glyph, _)| glyph.top - glyph.height - BORDER).min().unwrap_or(0);
    let height = high - low + 2 * pad;
    let mut field = vec![0u8; (width * height).max(0) as usize];
    for (glyph, at) in placed {
        let (w, h) = (glyph.width + 2 * BORDER, glyph.height + 2 * BORDER);
        if glyph.bitmap.len() < (w * h) as usize {
            continue;
        }
        let (x0, y0) = (pad + at + glyph.left - BORDER, pad + high - glyph.top - BORDER);
        for y in 0..h {
            for x in 0..w {
                let cell = &mut field[((y0 + y) * width + x0 + x) as usize];
                *cell = (*cell).max(glyph.bitmap[(y * w + x) as usize]);
            }
        }
    }
    (field, width as usize, height as usize)
}

pub fn baseline(text: &str) -> usize {
    let glyphs = glyphs();
    let high = text.chars().filter_map(|c| glyphs.get(&c)).map(|glyph| glyph.top + BORDER).max().unwrap_or(0);
    (8 + high + 24).max(0) as usize
}
