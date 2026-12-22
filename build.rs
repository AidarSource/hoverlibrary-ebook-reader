use std::{collections::BTreeMap, env, fs, path::PathBuf};
use ttf_parser::{
    Face, GlyphId, OutlineBuilder, RawFace, Tag,
    gpos::{PairAdjustment, PositioningSubtable},
};

struct Contours {
    points: Vec<(f32, f32, bool)>,
    ends: Vec<u16>,
    start: usize,
}

impl OutlineBuilder for Contours {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.points.len();
        self.points.push((x, y, true));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.points.push((x, y, true));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.points.push((x1, y1, false));
        self.points.push((x, y, true));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x0, y0, _) = *self.points.last().unwrap();
        for n in 1..=8 {
            let t = n as f32 / 8.;
            let u = 1. - t;
            self.points.push((
                u * u * u * x0 + 3. * u * u * t * x1 + 3. * u * t * t * x2 + t * t * t * x,
                u * u * u * y0 + 3. * u * u * t * y1 + 3. * u * t * t * y2 + t * t * t * y,
                true,
            ));
        }
    }
    fn close(&mut self) {
        let first = self.points[self.start];
        let last = *self.points.last().unwrap();
        if self.points.len() - self.start > 1
            && last.2
            && first.0.round() == last.0.round()
            && first.1.round() == last.1.round()
        {
            self.points.pop();
        }
        self.ends.push((self.points.len() - 1) as u16);
    }
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("icon.ico")
            .set("FileDescription", "HoverLibrary")
            .set("ProductName", "HoverLibrary")
            .compile()
            .unwrap();
        println!("cargo:rerun-if-changed=icon.ico");
    }
    println!("cargo:rerun-if-changed=fonts/Inter.ttf");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let data = fs::read("fonts/Inter.ttf").unwrap();
    for (target, weight, optical) in [
        ("Inter-400.ttf", 400., None),
        ("Inter-500.ttf", 500., None),
        ("Inter-600.ttf", 600., None),
        ("Inter-700.ttf", 700., None),
        ("InterDisplay-700.ttf", 700., Some(32.)),
    ] {
        let raw = RawFace::parse(&data, 0).unwrap();
        let mut face = Face::parse(&data, 0).unwrap();
        face.set_variation(Tag::from_bytes(b"wght"), weight)
            .unwrap();
        if let Some(size) = optical {
            face.set_variation(Tag::from_bytes(b"opsz"), size).unwrap();
        }
        let count = face.number_of_glyphs();
        let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
        for record in raw.table_records {
            let tag = record.tag.to_bytes();
            if [
                b"fvar", b"gvar", b"avar", b"HVAR", b"MVAR", b"STAT", b"cvar", b"VVAR", b"DSIG",
                b"kern",
            ]
            .contains(&&tag)
            {
                continue;
            }
            let start = record.offset as usize;
            tables.insert(tag, data[start..start + record.length as usize].to_vec());
        }
        {
            for tag in [b"GPOS", b"GSUB", b"GDEF"] {
                tables.remove(tag);
            }
            let mut glyf = vec![];
            let mut loca = vec![0u32];
            let mut hmtx = vec![];
            let mut widest = 0u16;
            let mut most_points = 0u16;
            let mut most_contours = 0u16;
            for id in 0..count {
                let glyph = GlyphId(id);
                let mut contours = Contours {
                    points: vec![],
                    ends: vec![],
                    start: 0,
                };
                face.outline_glyph(glyph, &mut contours);
                let advance = face.glyph_hor_advance(glyph).unwrap_or(0);
                widest = widest.max(advance);
                let mut left = 0i16;
                if !contours.points.is_empty() {
                    let points: Vec<(i16, i16, bool)> = contours
                        .points
                        .iter()
                        .map(|&(x, y, on)| (x.round() as i16, y.round() as i16, on))
                        .collect();
                    let min_x = points.iter().map(|p| p.0).min().unwrap();
                    let min_y = points.iter().map(|p| p.1).min().unwrap();
                    let max_x = points.iter().map(|p| p.0).max().unwrap();
                    let max_y = points.iter().map(|p| p.1).max().unwrap();
                    left = min_x;
                    most_points = most_points.max(points.len() as u16);
                    most_contours = most_contours.max(contours.ends.len() as u16);
                    for value in [contours.ends.len() as i16, min_x, min_y, max_x, max_y] {
                        glyf.extend(value.to_be_bytes());
                    }
                    for end in &contours.ends {
                        glyf.extend(end.to_be_bytes());
                    }
                    glyf.extend(0u16.to_be_bytes());
                    for point in &points {
                        glyf.push(u8::from(point.2));
                    }
                    let mut previous = 0i16;
                    for point in &points {
                        glyf.extend((point.0.wrapping_sub(previous)).to_be_bytes());
                        previous = point.0;
                    }
                    let mut previous = 0i16;
                    for point in &points {
                        glyf.extend((point.1.wrapping_sub(previous)).to_be_bytes());
                        previous = point.1;
                    }
                    while glyf.len() % 4 != 0 {
                        glyf.push(0);
                    }
                }
                loca.push(glyf.len() as u32);
                hmtx.extend(advance.to_be_bytes());
                hmtx.extend(left.to_be_bytes());
            }
            tables.insert(*b"glyf", glyf);
            tables.insert(
                *b"loca",
                loca.iter().flat_map(|n| n.to_be_bytes()).collect(),
            );
            tables.insert(*b"hmtx", hmtx);
            let head = tables.get_mut(b"head").unwrap();
            head[8..12].copy_from_slice(&[0; 4]);
            head[50..52].copy_from_slice(&1i16.to_be_bytes());
            let hhea = tables.get_mut(b"hhea").unwrap();
            hhea[10..12].copy_from_slice(&widest.to_be_bytes());
            hhea[34..36].copy_from_slice(&count.to_be_bytes());
            let maxp = tables.get_mut(b"maxp").unwrap();
            if maxp.len() >= 32 {
                let points = u16::from_be_bytes([maxp[6], maxp[7]]).max(most_points);
                let contours = u16::from_be_bytes([maxp[8], maxp[9]]).max(most_contours);
                maxp[6..8].copy_from_slice(&points.to_be_bytes());
                maxp[8..10].copy_from_slice(&contours.to_be_bytes());
            }
            let os2 = tables.get_mut(b"OS/2").unwrap();
            os2[4..6].copy_from_slice(&(weight as u16).to_be_bytes());
        }
        let mut lookups = vec![];
        if let Some(gpos) = face.tables().gpos {
            for script in gpos.scripts {
                for system in script.default_language.into_iter().chain(script.languages) {
                    for index in system.feature_indices {
                        if let Some(feature) = gpos.features.get(index)
                            && feature.tag == Tag::from_bytes(b"kern")
                        {
                            for lookup in feature.lookup_indices {
                                if !lookups.contains(&lookup) {
                                    lookups.push(lookup);
                                }
                            }
                        }
                    }
                }
            }
            lookups.sort();
        }
        let mut glyphs = vec![];
        if let Some(cmap) = face.tables().cmap {
            for subtable in cmap.subtables {
                if subtable.is_unicode() {
                    subtable.codepoints(|code| {
                        if let Some(glyph) = subtable.glyph_index(code)
                            && !glyphs.contains(&glyph)
                        {
                            glyphs.push(glyph);
                        }
                    });
                }
            }
        }
        glyphs.sort();
        let mut pairs: Vec<(u16, u16, i16)> = vec![];
        if let Some(gpos) = face.tables().gpos {
            for &first in &glyphs {
                for &second in &glyphs {
                    let mut total = 0f32;
                    for &index in &lookups {
                        let Some(lookup) = gpos.lookups.get(index) else {
                            continue;
                        };
                        for n in 0..lookup.subtables.len() {
                            let Some(PositioningSubtable::Pair(pair)) =
                                lookup.subtables.get::<PositioningSubtable>(n)
                            else {
                                continue;
                            };
                            let found = match pair {
                                PairAdjustment::Format1 { coverage, sets } => coverage
                                    .get(first)
                                    .and_then(|i| sets.get(i))
                                    .and_then(|set| set.get(second)),
                                PairAdjustment::Format2 {
                                    coverage,
                                    classes,
                                    matrix,
                                } => {
                                    if coverage.contains(first) {
                                        matrix.get((classes.0.get(first), classes.1.get(second)))
                                    } else {
                                        None
                                    }
                                }
                            };
                            if let Some((value, _)) = found {
                                total += value.x_advance as f32;
                                break;
                            }
                        }
                    }
                    let value = total.round() as i16;
                    if value != 0 {
                        pairs.push((first.0, second.0, value));
                    }
                }
            }
        }
        if !pairs.is_empty() {
            let mut columns: BTreeMap<u16, Vec<(u16, i16)>> = BTreeMap::new();
            for &(left, right, value) in &pairs {
                columns.entry(right).or_default().push((left, value));
            }
            let mut column_classes: Vec<Vec<(u16, i16)>> = vec![vec![]];
            let mut right_class: BTreeMap<u16, u16> = BTreeMap::new();
            for (right, column) in columns {
                let class = column_classes
                    .iter()
                    .position(|c| *c == column)
                    .unwrap_or_else(|| {
                        column_classes.push(column);
                        column_classes.len() - 1
                    });
                right_class.insert(right, class as u16);
            }
            let width = column_classes.len();
            let mut rows: BTreeMap<u16, Vec<i16>> = BTreeMap::new();
            for &(left, right, value) in &pairs {
                rows.entry(left).or_insert_with(|| vec![0; width])[right_class[&right] as usize] =
                    value;
            }
            let mut row_classes: Vec<Vec<i16>> = vec![];
            let mut left_class: BTreeMap<u16, usize> = BTreeMap::new();
            for (left, row) in rows {
                let class = row_classes
                    .iter()
                    .position(|r| *r == row)
                    .unwrap_or_else(|| {
                        row_classes.push(row);
                        row_classes.len() - 1
                    });
                left_class.insert(left, class);
            }
            let right_first = *right_class.keys().next().unwrap();
            let right_last = *right_class.keys().last().unwrap();
            let mut right_table = vec![];
            right_table.extend(right_first.to_be_bytes());
            right_table.extend((right_last - right_first + 1).to_be_bytes());
            for glyph in right_first..=right_last {
                right_table
                    .extend((right_class.get(&glyph).copied().unwrap_or(0) * 2).to_be_bytes());
            }
            let mut groups: Vec<Vec<usize>> = vec![vec![]];
            for class in 0..row_classes.len() {
                let members: Vec<u16> = left_class
                    .iter()
                    .filter(|(_, c)| groups.last().unwrap().contains(c) || **c == class)
                    .map(|(g, _)| *g)
                    .collect();
                let span = members.last().unwrap() - members.first().unwrap() + 1;
                let size = 14
                    + 4
                    + 2 * span as usize
                    + right_table.len()
                    + (groups.last().unwrap().len() + 1) * width * 2;
                if size > 65_000 {
                    groups.push(vec![]);
                }
                groups.last_mut().unwrap().push(class);
            }
            let mut kern = vec![];
            kern.extend(0u16.to_be_bytes());
            kern.extend((groups.len() as u16).to_be_bytes());
            for group in groups {
                let members: Vec<(u16, usize)> = left_class
                    .iter()
                    .filter(|(_, c)| group.contains(c))
                    .map(|(g, c)| (*g, *c))
                    .collect();
                let left_first = members.first().unwrap().0;
                let left_last = members.last().unwrap().0;
                let left_offset = 14usize;
                let right_offset = left_offset + 4 + 2 * (left_last - left_first + 1) as usize;
                let array_offset = right_offset + right_table.len();
                let length = array_offset + group.len() * width * 2;
                assert!(length <= 65_535);
                kern.extend(0u16.to_be_bytes());
                kern.extend((length as u16).to_be_bytes());
                kern.extend([2u8, 1u8]);
                kern.extend(((width * 2) as u16).to_be_bytes());
                kern.extend((left_offset as u16).to_be_bytes());
                kern.extend((right_offset as u16).to_be_bytes());
                kern.extend((array_offset as u16).to_be_bytes());
                kern.extend(left_first.to_be_bytes());
                kern.extend((left_last - left_first + 1).to_be_bytes());
                for glyph in left_first..=left_last {
                    let value = members
                        .iter()
                        .find(|(g, _)| *g == glyph)
                        .map_or(0, |(_, c)| {
                            array_offset + group.iter().position(|x| x == c).unwrap() * width * 2
                        });
                    kern.extend((value as u16).to_be_bytes());
                }
                kern.extend(&right_table);
                for &class in &group {
                    for value in &row_classes[class] {
                        kern.extend(value.to_be_bytes());
                    }
                }
            }
            tables.insert(*b"kern", kern);
        }
        let mut file = vec![];
        let n = tables.len() as u16;
        let mut search = 1u16;
        let mut selector = 0u16;
        while search * 2 <= n {
            search *= 2;
            selector += 1;
        }
        file.extend(0x0001_0000u32.to_be_bytes());
        file.extend(n.to_be_bytes());
        file.extend((search * 16).to_be_bytes());
        file.extend(selector.to_be_bytes());
        file.extend((n * 16 - search * 16).to_be_bytes());
        let mut offset = 12 + 16 * tables.len();
        let mut body = vec![];
        for (tag, table) in &tables {
            let mut padded = table.clone();
            while padded.len() % 4 != 0 {
                padded.push(0);
            }
            let sum = padded.chunks(4).fold(0u32, |a, c| {
                a.wrapping_add(u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
            });
            file.extend(tag);
            file.extend(sum.to_be_bytes());
            file.extend((offset as u32).to_be_bytes());
            file.extend((table.len() as u32).to_be_bytes());
            offset += padded.len();
            body.extend(padded);
        }
        file.extend(body);
        fs::write(out.join(target), file).unwrap();
    }
}
