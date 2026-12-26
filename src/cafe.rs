use super::*;
use conversations::CONVERSATIONS;
use std::io::Write;

pub(super) const WIDTH: f32 = 432.;
pub(super) const HEIGHT: f32 = 258.;

pub(super) struct Cafe {
    home: PathBuf,
    pub(super) outfits: Option<[usize; 2]>,
    pub(super) draw: usize,
    pub(super) story: usize,
    pub(super) turn: usize,
    pub(super) elapsed: f32,
    pub(super) paused: bool,
    shown: Option<(usize, bool)>,
    clock: Option<(u64, f64)>,
    picture: Option<(TextureHandle, Arc<ColorImage>)>,
}

impl Cafe {
    pub(super) fn new(home: &std::path::Path) -> Self {
        let (outfits, story) = fs::read_to_string(home.join("cafe.txt"))
            .ok()
            .and_then(|s| {
                let (a, b) = s.split_once(' ')?;
                Some((
                    match a.parse::<usize>().ok()? {
                        25 => Some([5, 5]),
                        n @ 0..25 => Some([n % 5, n / 5]),
                        _ => None,
                    },
                    b.parse::<usize>().ok()? % CONVERSATIONS.len(),
                ))
            })
            .unwrap_or_default();
        Self {
            home: home.into(),
            outfits,
            draw: getrandom::u32().unwrap_or_default() as usize,
            story,
            turn: 0,
            elapsed: 0.,
            paused: false,
            shown: None,
            clock: None,
            picture: None,
        }
    }
}

pub(super) struct Coffee<'a> {
    pub(super) state: &'a mut Cafe,
    pub(super) corner: Pos2,
    pub(super) folded: bool,
    pub(super) live: bool,
    pub(super) animate: bool,
    pub(super) kazakh_day: bool,
}

impl Widget for Coffee<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Self {
            state,
            corner,
            folded,
            live,
            animate,
            kazakh_day,
        } = self;
        let ctx = ui.ctx();
        let id = Id::new("coffee");
        let p = ui.painter();
        let ink = Color32::from_rgb(89, 47, 29);
        let label = p.layout_no_wrap(
            "Buy me a coffee".into(),
            FontId::new(14., FontFamily::Name("SemiBold".into())),
            ink,
        );
        let width = if folded {
            240.
        } else {
            WIDTH.min(ctx.screen_rect().width() - 232.)
        };
        let unit = width / 180.;
        let end = if folded {
            corner - vec2(0., 50.)
        } else {
            corner
        };
        let start = end - vec2(width, 68. * unit);
        let center = start + vec2(width / 2., 50. * unit);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let over = live
            && pointer.is_some_and(|pos| {
                ctx.read_response(id)
                    .is_some_and(|r| r.rect.contains(pos) && r.hovered())
            });
        let open = ctx.animate_bool_with_time_and_easing(
            id.with("open"),
            over || !folded,
            if animate { 0.2 } else { 0. },
            emath::easing::cubic_out,
        );
        let size = if folded {
            vec2(40. + (label.size().x + 18.) * open, 40.)
        } else {
            vec2(label.size().x + if width < 380. { 26. } else { 54. }, 37.)
        };
        let area = if folded {
            Rect::from_min_max(corner - size, corner)
        } else {
            Rect::from_center_size(center, size)
        };
        let response = ui
            .interact(area, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let glow = ctx.animate_bool_with_time_and_easing(
            id.with("glow"),
            over,
            if animate { 0.24 } else { 0. },
            emath::easing::cubic_out,
        );
        let card = ctx.animate_bool_with_time_and_easing(
            id.with("card"),
            folded && over && pointer.is_some_and(|pos| area.contains(pos)),
            if animate { 0.24 } else { 0. },
            emath::easing::cubic_out,
        );
        let press = ctx.animate_bool_with_time(
            id.with("press"),
            live && response.is_pointer_button_down_on(),
            if animate { 0.08 } else { 0. },
        );
        let running = live && !folded && !over && !state.paused && ctx.input(|i| i.focused);
        let now = ctx.input(|i| i.time);
        let frame = ctx.cumulative_frame_nr();
        if running
            && let Some((prev, time)) = state.clock
            && prev + 1 == frame
        {
            state.elapsed += (now - time).clamp(0., if animate { 1. } else { 20. }) as f32;
        }
        state.clock = running.then_some((frame, now));
        if !folded || card > 0. {
            let mut p = p.clone();
            if folded {
                p.multiply_opacity(card);
                let back = Rect::from_min_max(start - vec2(10., 60.), end + vec2(10., 10.));
                p.add(
                    epaint::Shadow {
                        offset: [0, 4],
                        blur: 16,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(75, 36, 10, 45),
                    }
                    .as_shape(back, 17),
                );
                p.rect_filled(back, 17, WARM);
            }
            let (line, typing, duration) = loop {
                let line = CONVERSATIONS[state.story][state.turn];
                let typing = line.chars().count() as f32 * 0.11;
                let duration = typing
                    + (line.split_whitespace().count() as f32 * 0.95).max(6.)
                    + if state.turn == 3 { 2. } else { 0. };
                if state.elapsed < duration {
                    break (line, typing, duration);
                }
                state.elapsed -= duration;
                state.turn = (state.turn + 1) % 4;
                if state.turn == 0 {
                    state.story = (state.story + 1) % CONVERSATIONS.len();
                }
            };
            let outfits = if kazakh_day {
                [5, 5]
            } else if let Some(current) = state.outfits
                && state.shown.is_some_and(|(_, fixed)| !fixed)
            {
                current
            } else {
                let draw = state.draw;
                match state.outfits {
                    Some([5, 5]) => [draw % 5, draw / 5 % 5],
                    Some(_) if draw % 5 == 4 => [5, 5],
                    Some([a, b]) => [(a + 1 + draw % 5) % 5, (b + 1 + draw / 5 % 4) % 5],
                    None if draw % 6 == 5 => [5, 5],
                    None => [draw / 6 % 5, draw / 30 % 5],
                }
            };
            state.outfits = Some(outfits);
            let next_story = if folded {
                state.shown.map_or(state.story, |(next, _)| next)
            } else {
                (state.story + 1) % CONVERSATIONS.len()
            };
            let saved = if outfits == [5, 5] {
                25
            } else {
                outfits[0] + 5 * outfits[1]
            };
            if state.shown.replace((next_story, kazakh_day)) != Some((next_story, kazakh_day))
                && let Ok(mut file) = tempfile::NamedTempFile::new_in(&state.home)
                && write!(file, "{saved} {next_story}").is_ok()
            {
                let _ = file.persist(state.home.join("cafe.txt"));
            }
            let t = state.elapsed;
            let speaker = (state.story + state.turn) % 2;
            let cheering = folded || glow > 0.35;
            if running {
                let delay = if !animate {
                    (duration - t).max(0.1)
                } else if (typing + 0.65..typing + 3.45).contains(&t) {
                    0.032
                } else if t < typing + 0.65 {
                    0.04
                } else {
                    0.12
                };
                ctx.request_repaint_after(Duration::from_secs_f32(delay));
            }
            let mut image = ColorImage::filled([180, 68], Color32::TRANSPARENT);
            for (side, outfit) in outfits.into_iter().enumerate() {
                let woman = side == 1;
                let speaking = side == speaker && t < typing && animate && !cheering;
                let sip = if side != speaker && animate {
                    let at = t - typing - 0.65;
                    emath::easing::cubic_in_out((at / 0.85).clamp(0., 1.))
                        * emath::easing::cubic_in_out(((2.8 - at) / 0.95).clamp(0., 1.))
                        * (1. - glow)
                } else {
                    0.
                };
                let clock = if animate { t + 1.57 * side as f32 } else { 0. };
                let blink = (clock % 3.97 > 3.78) || sip > 0.92;
                let nod = if speaking { (t * 4.6).sin() * 0.75 } else { 0. };
                let lean = (1.8 * sip + nod).round() as i32;
                let lift = (2.8 * glow - nod - sip + 0.6 * (clock * 2.).sin()).round() as i32;
                let cloth = if woman {
                    [
                        [0x413460, 0x504981, 0x767cb6, 0xb9c4e6],
                        [0x945120, 0xbd762e, 0xf4b855, 0xffdf93],
                        [0x843e48, 0xb96166, 0xe68a82, 0xffbca6],
                        [0x5a395e, 0x915978, 0xbd86aa, 0xf7bad1],
                        [0x265751, 0x3e8171, 0x6bb39a, 0xa0d5b2],
                        [0x731f44, 0xa62a51, 0xd6425c, 0xf17771],
                    ][outfit]
                } else {
                    [
                        [0x304751, 0x44696f, 0x659496, 0xa8c8b6],
                        [0x693b37, 0xa14d38, 0xd7754b, 0xffad68],
                        [0x824627, 0xbe6e2d, 0xec9f40, 0xffd479],
                        [0x453249, 0x775170, 0xb0788a, 0xe6a6a3],
                        [0x374637, 0x567048, 0x89a564, 0xc2d594],
                        [0x123551, 0x145779, 0x137fa1, 0x4ebdc7],
                    ][outfit]
                };
                let mut layers: Vec<(i32, i32, &[&str])> = Vec::with_capacity(160);
                layers.push((3, 62, &[
                    "...........::::::::::::::::::::::::::::::::::..............:::::::::::::",
                    "....:::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::",
                    ":::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::",
                    ".......::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::",
                    "...................::::::::::::::::::::::::::::::",
                ]));
                layers.push((
                    5,
                    30,
                    &[
                        ".#######",
                        "#AAAAAa#",
                        "#ABBAba#",
                        "#ABAaba#",
                        "#ABabba#",
                        "#Aabba#",
                        "#Aabba#",
                        "#Aabba#",
                        "#Aabba#",
                        ".#Aaba#",
                        ".#Aaba#",
                        ".#Aaba#",
                        ".#Aaba#",
                        ".#Aaba#",
                        "..#Aab#",
                        "..#Aab#",
                        "..#Aab#",
                        "..#Aab####################",
                        "..#ABAAAAAAAAAAAAAAAAAAAAA#",
                        "..#aabbbbaaaaaaaaaaaaaaabb#",
                        "...#######################",
                        "....#ab#.............#ab#",
                        "....#ab#.............#ab#",
                        "....#ab#.............#ab#",
                        "....#ab#.............#ab#",
                        "...#ab#...............#ab#",
                        "...#ab#...............#ab#",
                        "...#ab#...............#ab#",
                        "...#ab#...............#ab#",
                        "...#ab#...............#ab#",
                        "..#ab#.................#ab#",
                        "..#ab#.................#ab#",
                        "..#ab#.................#ab#",
                        "..####.................####",
                    ],
                ));
                layers.push((
                    14,
                    42,
                    &[
                        ".########################",
                        "#nJJJJJJJJJJJJJJJJJJJjjjj#",
                        "#nJJJJJJjjjjjjjjjjJJJJJjjj#",
                        "#nnnJJJJJJJJJJJJjjjjJJJJjj#",
                        ".#nnnnnnnnnnnnJJJJJJJJJJJj#",
                        "..################nnnJJJJJ#",
                        "...............#nJJJ#nJJJJ#",
                        "...............#nJJJ#nJJJJ#",
                        "...............#nJJJ#nJJJJ#",
                        "...............#nJJJ#nJJJJ#",
                        "...............#nJJJ#nJJJJ#",
                        "...............#nJJJ#nJJJJ#",
                        "...............#nJJJ#nJJJJ#",
                        "...............#nJJJ#nJJJJ#",
                        "...............#jjjj#jjjjj#",
                        "................#qqq#qqqq#",
                        "................#wiw#wiww#",
                        "...............#bbnb#bAab##",
                        "..............#baiba#bAAiwb##",
                        "..............#bbbaab#baaaiiaa##",
                        "..............#iiiiii#iiiiiiiii#",
                        "...............################",
                    ],
                ));
                if woman {
                    layers.push((
                        15,
                        43,
                        &[
                            ".#xxXxxxxVVVVVVVVvvVVVV##",
                            "#XxXXxxxVVVVVVVvvvVVVxxxX#",
                            "#xxXxxxxVVVVVVVVVVVxxXxxX#",
                            ".#xxxxxVVVVVVVVVVxxXxxVxX#",
                            "..#################XxVVxxV#",
                            "...............#xXXxVVVxxV#",
                            "...............#xXXxVVVxVV#",
                            "...............#xXxVVVVxVV#",
                            "...............#xXxVvVVxVV#",
                            "...............#xXxVVVvxVV#",
                            "..............#xxXxVVVVxVV#",
                            "..............#xXxxiiiivvi#",
                            "..............#iiiiivvvvvv#",
                            "...............###########",
                        ],
                    ));
                    layers.push((
                        9 + lean,
                        13 - lift,
                        &[
                            ".......##########",
                            "......#kkkkkkkkkkk#",
                            ".....#hhhhhhhhhhhhk#",
                            "....#hmmmmmmmmmmmmhk#",
                            "....#hhhhhhkkkkkhhhkk#",
                            "....#hhhhhhhhhhkhhhkk#",
                            "...#hhhhhhhhhhhhhhhhkk#",
                            "...#mhhhhhhhhhhhhhhhkk#",
                            "...#mhhhhhhhhhhhhhhhkk#",
                            "...#mhhhhhhhhhhhhhhhkk#",
                            "...#mhhhhhhhhhhhhhhhkk#",
                            "...#mhhkhhhhhhhhhhhhkk#",
                            "..#mhhhkhhhhhhhhhhhhhkk#",
                            "..#mhhhkhhhhhhhhhhhhhkk#",
                            "..#mhhhkhhhhhhhhhhhhkkk#",
                            "..#mhhhkhhhhhhhhhhhhkk#",
                            ".#mhhkhkhhhhhhhhhhhhkk#",
                            ".#mhhkhkkhhhhhhhhhhkk#",
                            ".#hhkhhkhhhhhhhhhhkkk#",
                            "#hhkhhhkhhhhhhkhhhkk#",
                            "#khkhhhkhkkhkkhk#kk#",
                            ".#k#khkk#kk#k###.##",
                            "..#.#kk#..#",
                            ".....##",
                        ],
                    ));
                }
                let body = 28 - (glow * 2.).round() as i32;
                layers.push((
                    12,
                    body,
                    &[
                        ".......#######",
                        "......#dsssssd#",
                        ".....#Xdssssppd#",
                        "....#vVXddddssXV#",
                        "...#vvVVXxxxxXVVV#",
                        "..#vVVVVVXxxXVVVVV#",
                        "..#VVVVVVVXXVVVVvV#",
                        ".#xVVVVVVVVVVVVVVvV#",
                        ".#xVVVVVVVVVVVVVVVV#",
                        ".#xxVVVVVVVVVVVVVVV#",
                        ".#xxVVVVVVVVVVVVVVV#",
                        ".#xxxVVVVVVVVVVVVVV#",
                        ".#XxxVVVVVVVVVVVVVx#",
                        ".#XxxVVxxVVVVVVVxxx#",
                        "#xXxxxxxxxxxxxxxxxx#",
                        "#Xxxxxxxxxxxxxxxxxx#",
                        ".#XXXXXXXXXXXXXXXXX#",
                        "..#################",
                    ],
                ));
                layers.push(match outfit {
                    5 if woman => (
                        15,
                        body + 2,
                        &[
                            "...Gwi...iwG",
                            "..xGYwwwwwYGx",
                            ".xGYGwiwiwGYGx",
                            ".VxGYwwwwwYGxV",
                            ".VVxGYwwwYGxVV",
                            ".GgVxGYwYGxVgG",
                            ".gGVVxGYGxVVGg",
                            ".VggVVGwGVVggV",
                            ".VVGVgYGYgVGVV",
                            ".gGGVVGwGVVGGg",
                            ".GVVVgYGYgVVVG",
                            ".GGGGGGwGGGGGG",
                            ".gYgGYYGYYGgYg",
                        ],
                    ),
                    5 => (
                        15,
                        body + 2,
                        &[
                            "...XG.....GX",
                            "..XVGGiiiGGVX",
                            ".XGxGGwwwGGxGX",
                            ".VGVxGGwGGxVGV",
                            ".VGGVGgwgGVGGV",
                            ".GgVxGYwYGxVgG",
                            ".VGxxGYwYGxxGV",
                            ".GGVxGYwYGxVGG",
                            ".gVVxGYwYGxVVg",
                            ".VGgxGYwYGxgGV",
                            ".VGGxGYwYGxGGV",
                            ".XXXXXXXXXXXXXX",
                            ".gGGGGYwYGGGGGg",
                            ".XXXxGYwYGxXXXX",
                        ],
                    ),
                    2 if woman => (
                        16,
                        body + 2,
                        &[
                            "..#v.......v#",
                            "..Vvi.....ivV",
                            "..VviisssiivV",
                            "..VxvwwpwwvxV",
                            "..VVxvwwwvxVV",
                            "..VVVxvwvxVVV",
                            "..vVVVXYXVVVv",
                            "..VVVVVxVVVVV",
                            "..VVVVVwVVVVV",
                            "..VVVVVxVVVVV",
                            "..VVVVVwVVVVV",
                            "..VVVVVxVVVVV",
                        ],
                    ),
                    0 if woman => (
                        16,
                        body + 2,
                        &[
                            "..Xww......iX",
                            ".Xwwwi....iwwX",
                            ".vXwwwissiwwwX",
                            "..vXwwwwwwwwX",
                            "..VVXeewweeXV",
                            "..VVVeeYeeVVV",
                            "..VVVeVxVeVVV",
                            "..VVVeVxVeVVV",
                            "..VVVVVYVVVVV",
                            "..VVVVVxVVVVV",
                            "..VVVVVYVVVVV",
                        ],
                    ),
                    0 => (
                        16,
                        body + 2,
                        &[
                            ".#vvX......#v#",
                            "#viww#....#wi#",
                            ".#viww####wiq#",
                            "..#vivixxiwq#",
                            "...#vixxxxq#",
                            "....##VxxV#",
                            "......Vx#VV",
                            "......VxwVV",
                            "......Vx#VV",
                            "......Vx#VVVvvv",
                            "......VxwVVVxxx",
                            "......Vx#VVVxxx",
                            "......Vx#VVVxx",
                        ],
                    ),
                    1 => (
                        14,
                        body + 4,
                        &[
                            "..vVxxxx......x",
                            "...XvVVvxxxxxxvX",
                            "....XxVVVVVVVxX",
                            ".....XXXXXXXXX",
                            "...wwwwwwwwwwwww",
                            "...iiiiiiiiiiiii",
                            "...VVVVVVVVVVVVV",
                            "...VVVVVVVVVVVVV",
                            "...wwwwwwwwwwwww",
                            "...iiiiiiiiiiiii",
                        ],
                    ),
                    2 => (
                        16,
                        body + 2,
                        &[
                            "...#x......X",
                            "..#VvXddddXvV#",
                            ".#vvVVXssXVvvV#",
                            "..XvXxX##XxxVX",
                            "..Xx#iwwwww#xX",
                            "...Xx#iwwwi#xX",
                            "...Xx#iwwwi#xX",
                            "...Xx#iwwwi#xX",
                            "...Xy#iwwwi#yX",
                            "...Xx#iwwwi#xX",
                            "...Xx#iwwwi#xX",
                            "...Xx#iwwwi#xX",
                            "...Xy#iwwwi#yX",
                        ],
                    ),
                    3 => (
                        16,
                        body + 2,
                        &[
                            "...XXXXXXXXXX",
                            "...xvVvVvVvVx",
                            "...xVVVVVVVVx",
                            "...XXXXXXXXXX",
                            "...VVVVVVVVVVV",
                            "...VvVVvVVVvVV",
                            "...VVVVVVVVVVV",
                            "...VVvVVVvVVVv",
                            "...VVVVVVVVVVV",
                            "...VvVVvVVVvVV",
                        ],
                    ),
                    _ => (
                        16,
                        body + 3,
                        &[
                            ".#njJ#......#jJ#",
                            ".#njJ#......#jJ#",
                            ".#njJ#......#jJ#",
                            ".#nYj########YJ#",
                            ".#nJjjjjjjjjjJJ#",
                            ".#nJJJJJJJJJJJJ#",
                            ".#nJJjjjjjjjjJJ#",
                            ".#nJJJnnnnnnJJJ#",
                            ".#nJJJjJJJJjJJJ#",
                            ".#nJJJjJJJJjJJJ#",
                            ".#nJJJJjjjjJJJJ#",
                            ".#nJJJJJJJJJJJJ#",
                        ],
                    ),
                });
                if woman {
                    let x = 11 + lean;
                    let y = 6 - lift;
                    layers.push((
                        x,
                        y,
                        &[
                            ".........kkkkkkkk",
                            "......kkkhhmmhhhhkkk",
                            "....kkhmmmmmmmmhhhhhkk",
                            "...khhmmhhhhhmhhmmhhhhk",
                            "..khmmhhhhhhmmhhhhmhhhhk",
                            ".khmhhhhhmmmhmmhhmhmhhhk",
                            ".kmhmmhmllmmhmhhmmhmhmhhk",
                            "khmmlmhlmmhmmlmhmlmmhmmhk",
                            "khmmhhmhhhhkhhhkhhhkhhmhk",
                            "khmhhhhhhhkhhkhkhhhkhkhhk",
                            "khmhhhkhhhkhskhkhhskhskhk",
                            "khmhhkhhhkspsskhsspspsphk",
                            "khhhkkhmhkpppppspppppppsk",
                            "khhksshmhkppppppppppppppk",
                            "khhksshmhkppppppppppppppk",
                            "khhhkshmhkppppppppppppppk",
                            "khhhkYhmhkppppppppppppppk",
                            "khhhkwhmhkPffPfppppppPffk",
                            "khhkkkhmhksPPPpppppppPpsk",
                            "khhkhkhmhkspppppppppppsk",
                            "khkhhkhmhkhssppppppppsk",
                            "khkhhkhmhkkhssppppppsk",
                            "khkhhkhmhkhkkhssssssk",
                            "khkhhkhmhkh..kkkkkkk",
                            "khhmhkhhhk",
                            "khhmhkhhhk",
                            ".khmhkhhhk",
                            ".khhhkkhhk",
                            "..khhkkhk",
                            "..khhkkhk",
                            "...khk.kk",
                            "....kk..k",
                        ],
                    ));
                    layers.push((x + 2, y + 10, &[".P..P", "..ff", "..ff", ".P..P"]));
                    layers.push((
                        x + 11,
                        y + 11 - i32::from(speaking && nod > 0.),
                        &["..bbb.....bb"],
                    ));
                    layers.push((
                        x + 10,
                        y + 13,
                        if cheering {
                            &["", "..kk......kk", ".k..k....k..k", "k....k..k....k"]
                        } else if blink {
                            &["", "", "k....k..k...k", ".kkkk....kkk"]
                        } else {
                            &[
                                "k.kkkk...kkkk",
                                ".kkwwk...kwkk",
                                "..wkbk...wkbk",
                                "..wbYk...wbYk",
                            ]
                        },
                    ));
                    layers.push((x + 18, y + 17, &["s"]));
                    layers.push((
                        x + 15,
                        y + 19,
                        if cheering {
                            &["oooooo", "owwwwo", "orrrro", ".orro."]
                        } else if speaking && (t * 21.).sin() > 0.25 {
                            &[".ooo", ".owoo", "..ro"]
                        } else if speaking && (t * 21.).sin() > -0.55 {
                            &[".oooo", "..rr"]
                        } else {
                            &["o...o", ".ooo"]
                        },
                    ));
                } else {
                    let face = 11 + lean;
                    let top = 6 - lift;
                    layers.push((
                        face,
                        top,
                        &[
                            ".........###..###",
                            "......###hhh##hmm###",
                            "....##hmmmhhmmmmmhmh##",
                            "..##hmmmllmmmmhhhhhmmh#",
                            "...#hmmhhmmhhhhhmhhhmhh#",
                            "..#hhhhhhhhhmmhhmmhhhhhh#",
                            ".#hmmmhhmmhhmmhhhhhkkhh#",
                            ".#hmhhhhmhhkhhhkhhksdhh#",
                            "..#hhhhhhhkhhkkshhspssh#",
                            ".#hhhhkhkkhkkssshspppds#",
                            ".#hhhkhkhkhsspppspppppp#",
                            ".#khkhhkkhspppppppppppp#",
                            "..#khkkhhsppppppppppppp#",
                            "..#kkkkkhsppppppppppppp#",
                            "..#kk##khsppppppppppppp#",
                            "...k#ps#ksppppppppppppp#",
                            "...##spskspppppppppsppp#",
                            "....##ssdsprrrppppppprr#",
                            "....#k##dspppppppppppps#",
                            ".....#k#dsppppppppppps#",
                            "......##dssppppppppps#",
                            "........#ddsspppppps#",
                            ".........##dsssssss#",
                            "...........########",
                        ],
                    ));
                    layers.push((
                        face + 11,
                        top + 11 - i32::from(speaking && nod > 0.),
                        &[".####.....##", "#........."],
                    ));
                    layers.push((
                        face + 11,
                        top + 13,
                        if cheering {
                            &[".##......##", "#..#....#..#"]
                        } else if blink {
                            &["..", "####....###"]
                        } else {
                            &[".###....###", ".#w#....#w#", ".#k#....#k#"]
                        },
                    ));
                    layers.push((face + 18, top + 16, &["s", "d"]));
                    layers.push((
                        face + 9,
                        top + 18,
                        &["d", ".d", "..d.d...", "....d.d.d.d", "......dddd"],
                    ));
                    layers.push((
                        face + 15,
                        top + 18,
                        if cheering {
                            &["#####", "#www#", "#oo#", ".rr."]
                        } else if speaking && (t * 21.).sin() > 0.25 {
                            &[".###", ".#o#", "..r"]
                        } else if speaking && (t * 21.).sin() > -0.55 {
                            &["####", ".oo"]
                        } else {
                            &["...#", "###"]
                        },
                    ));
                }
                if outfit == 5 {
                    if woman {
                        layers.push((
                            27,
                            48,
                            &[
                                "...#wwiwwwiwiw#",
                                "...#wiwwwiwiww#",
                                "..#wiwwwwiwiww#",
                                "..#wwiwiiwwiiw#",
                                "..#GGGGGGGGGGG#",
                                "..#gxxGGxxGGxx#",
                                "..#GGGGGGGGGGG#",
                                ".#wwiiwwwiiwww#",
                                ".#iwwiwiwwiwiw#",
                                ".#QiiQiiQiiQii#",
                                "..############",
                            ],
                        ));
                    } else {
                        layers.push((
                            13 + lean,
                            (3 - lift).max(0),
                            &[
                                "......##########",
                                "...###xVVvvvvVVx###",
                                "..#xVVvvvvVVVVVVVxx#",
                                ".#VvvVVVVVVVVVVVxxxX#",
                                ".#GGGGGGGGGGGGGGGGGG#",
                                ".#XxGGxxGGxxGGxxGGxX#",
                                ".#xGxxGGxxGGxxGGxxGx#",
                                ".#XxGGxxGGxxGGxxGGxX#",
                                ".#ggGGGGGGGGGGGGGGgg#",
                                "..##################",
                            ],
                        ));
                        layers.push((
                            15,
                            43,
                            &[
                                "#xVVVVVxxGGxxVVVx",
                                "#xxVVVVVxGGxVVVVx",
                                "#GGGGGGGGGGGGGGGG",
                                ".#xxxxxxxxxxxxxxx",
                            ],
                        ));
                    }
                }
                layers.push((
                    31,
                    39,
                    &[
                        "...########################################################",
                        "..#BAAAAAAAAAAAAAABBAAAAAAAAAAAAAAAAAAAAAAAAABBAAAAAAAABBAA",
                        ".#BAAAaaaaaaaaaaaaaAAAAAaaaaaaaAAAaaaaaaaaaaaaaaaaaaaAAAAAA",
                        "#BAAAAAAAAAAAAAAABBBAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAAAA",
                        "#BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB",
                        "#Aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                        "#Aaaaabbbbaaaaaaaaaaabbbaaaaaaaabbbbbbaaaaaaaaaaaaaaaaaaaaa",
                        "#aabbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                        ".##########################################################",
                        ".................#bbbbb#",
                        ".................#aabb#",
                        ".................#Aabb#",
                        ".................#Aabb#",
                        ".................#Aabb#",
                        "................#AAab#",
                        "................#Aaab#",
                        "................#Aabb#",
                        "................#Aabb#",
                        "................#Aabb#",
                        "...............#AAab#",
                        "...............#Aaab#",
                        "...............#Aabb#",
                        "...............#aabb#",
                        "...............######",
                    ],
                ));
                if !woman {
                    layers.push((
                        55,
                        28,
                        &[
                            "...################",
                            "..#teeeeeeeeeeeeeee#",
                            "..#e#wwwwwwwwwwwwi#",
                            "..#e#iiiiiiiEiiiiq#",
                            "..#EEEEEEEEEeEEEEEE#",
                            ".###################",
                            "#TtttttttttttttttT#",
                            ".#iwwwwwwwwwwwww#T#",
                            ".#qqiiiiiiiiiiii#T#",
                            "#TTTTTTTTTTTTTTTTT#",
                            ".#################",
                            "..#bbYbaaaaaaaYbbb#",
                            "..#aaYbbaaaaaaYaab#",
                            "...################",
                        ],
                    ));
                    layers.push((
                        80,
                        18,
                        &[
                            "...........uu",
                            "..........uttT",
                            ".........utttT.....uu",
                            "....TT...uttT....utttT",
                            "...TtuT..utT....utttT",
                            "...TttuT..T....uttTT",
                            "....TttuT.T...uTT",
                            ".....TTtt.T..TT..TTTT",
                            ".......TTTT.TT..TttuT",
                            "...uu....TTTT.TTtttT",
                            "..uttT....TTTTttTTT",
                            "..TttttT..TTTTTT",
                            "...TTtttTTTT",
                            "......TTTTT",
                            ".....###########",
                            "....#wiiiiiiiiiQ#",
                            "....#wiiiiiiiiQq#",
                            "....#qQQQQQQQQqq#",
                            ".....#wiieieiiq#",
                            ".....#wiieeeiiq#",
                            ".....#Qiiieiiqq#",
                            "......#iiiiqqq#",
                            ".......#######",
                        ],
                    ));
                } else {
                    layers.push((
                        54,
                        33,
                        &[
                            ".....######.......######",
                            "....#wwwwww##...##wwwwww#",
                            "...#wwiiiiiww###wwiiiiiww#",
                            "...#wwwwwwwwww#wwwwwwwwww#",
                            "..#wwiiiiiwwww#wwwwiiiiwww#",
                            "..#wwwwwwwwwww#wwwwwwwwwww#",
                            ".#iiiiiiiwwwww#wwwwwiiiiiii#",
                            "#TqqqqqqqqqiiE#iiqqqqqqqqqqT#",
                            "#TTTTTTTTTTTTe#TTTTTTTTTTTTT#",
                            ".############e##############",
                            "............Ee",
                        ],
                    ));
                }
                let mug_x = (37. - 9. * sip + 4. * glow).round() as i32;
                let mug_y = (32. - 8. * sip - 27. * glow).round() as i32;
                for free in [true, false] {
                    let gesture = if speaking {
                        (0.5 - 0.5 * (t * 3.6).cos()) * (1. - glow)
                    } else {
                        0.
                    };
                    let (shoulder, elbow, hand) = if free {
                        (
                            vec2(16., body as f32 + 8.),
                            vec2(15. - 10. * glow, 43. - 17. * glow),
                            vec2(24. - 21. * glow + gesture, 43. - 30. * glow - gesture * 5.),
                        )
                    } else {
                        (
                            vec2(29., body as f32 + 7.),
                            vec2(30. + 6. * glow - 4. * sip, 40. - 17. * glow - sip * 4.),
                            vec2(mug_x as f32 - 2., mug_y as f32 + 5.),
                        )
                    };
                    for outline in [true, false] {
                        for (from, to) in [(shoulder, elbow), (elbow, hand)] {
                            let steps = (to - from).abs().max_elem().ceil() as i32;
                            for step in 0..=steps {
                                let at = from + (to - from) * (step as f32 / steps.max(1) as f32);
                                layers.push((
                                    at.x.round() as i32 - 3,
                                    at.y.round() as i32 - 3,
                                    if outline {
                                        &[
                                            "..###..", ".#####.", "#######", "#######", "#######",
                                            ".#####.", "..###..",
                                        ]
                                    } else if outfit == 5 && to == hand && steps - step < 4 {
                                        &["", "..GGG", ".gYGYg", ".GxxXG", ".gYGYg", "..ggg"]
                                    } else if outfit == 5 && woman {
                                        &["", "..www", ".wwwwi", ".wiwwi", ".wiiiq", "..iiq"]
                                    } else if to == hand && steps - step < 4 {
                                        &["", "..www", ".wiiii", ".wiiiq", ".qiiqq", "..qqq"]
                                    } else if outfit == 1 && step < 3 && from == elbow {
                                        &["", "..iii", ".iiiii", ".iiiii", ".qqqqq", "..qqq"]
                                    } else {
                                        &["", "..vvv", ".vVVVx", ".VVVVx", ".xVVxx", "..xxx"]
                                    },
                                ));
                            }
                        }
                    }
                    if outfit == 5 && !woman {
                        layers.push((
                            elbow.x.round() as i32 - 2,
                            elbow.y.round() as i32 - 2,
                            &[".G.G.", "GxGxG", ".GGG.", "..G..", ".G.G."],
                        ));
                    }
                    if free {
                        let x = hand.x.round() as i32;
                        let y = hand.y.round() as i32;
                        layers.push((
                            x - 2,
                            y - 3,
                            if glow > 0.46 {
                                &[
                                    ".#.#.#", "#p#p#p#", "#ppppp#.", "#spppp##", "#sppppp#",
                                    ".#sss##", "..###",
                                ]
                            } else {
                                &[
                                    "..###", ".#ppp##", "#sppppp#", "#sppsss#", ".#ssss#", "..####",
                                ]
                            },
                        ));
                    }
                }
                if sip < 0.55 && glow < 0.3 {
                    for n in 0..2 {
                        for i in 0..7 {
                            let x = (clock * 3. + (n + i) as f32 * 0.79).sin().round() as i32;
                            layers.push((
                                mug_x + 3 + n * 4 + x,
                                mug_y - 2 - i,
                                if i < 4 { &["~"] } else { &["^"] },
                            ));
                        }
                    }
                }
                layers.push((
                    mug_x - 4,
                    mug_y,
                    &[
                        ".....#########",
                        "....#iaaaaaaaQ#",
                        "..###wwwiiiiii#",
                        ".#ii#wiiiiiiiq#",
                        "#q##Qwiieieiiq#",
                        "#q#.#wiieeeiiq#",
                        ".#qq#wiiieiiiq#",
                        "..####iiiiiiq#",
                        "......#qqqqq#",
                        ".......#####",
                    ],
                ));
                layers.push((
                    mug_x - 5,
                    mug_y + 2,
                    &["..###", ".#ppp#", "#sppps#", "#sppps#", ".#sss#", "..###"],
                ));
                if cheering {
                    for (x, y) in [(3, 5), (52, 18), (42, 23)] {
                        layers.push((x, y, &["..Y..", ".YwY.", "YwwwY", ".YwY.", "..Y.."]));
                    }
                    layers.push((
                        56,
                        6,
                        &[
                            ".ee.ee.", "eYeeeee", "eeeeeee", ".eeeee.", "..eee..", "...e...",
                        ],
                    ));
                }
                for (left, top, rows) in layers {
                    for (dy, row) in rows.iter().enumerate() {
                        let y = top + dy as i32;
                        for (dx, pixel) in row.bytes().enumerate() {
                            let x = left + dx as i32;
                            let x = if woman { 179 - x } else { x };
                            if !(0..180).contains(&x) || !(0..68).contains(&y) {
                                continue;
                            }
                            let rgb: u32 = match pixel {
                                b'#' => 0x442a2c,
                                b'k' => {
                                    if woman {
                                        0x241e2b
                                    } else {
                                        0x372434
                                    }
                                }
                                b'h' => {
                                    if woman {
                                        0x302836
                                    } else {
                                        0x50303a
                                    }
                                }
                                b'm' => {
                                    if woman {
                                        0x494059
                                    } else {
                                        0x754439
                                    }
                                }
                                b'l' => {
                                    if woman {
                                        0x7a6684
                                    } else {
                                        0xa76546
                                    }
                                }
                                b'd' => 0xb05a42,
                                b's' => {
                                    if woman {
                                        0xf4a186
                                    } else {
                                        0xe18a5d
                                    }
                                }
                                b'p' => {
                                    if woman {
                                        0xffdabf
                                    } else {
                                        0xffbc80
                                    }
                                }
                                b'P' => 0xffb8a2,
                                b'f' => 0xf69283,
                                b'r' => 0xf18265,
                                b'o' => 0xad4343,
                                b'w' => 0xfff6df,
                                b'i' => 0xffeac1,
                                b'Q' => 0xf0c490,
                                b'q' => 0xd09568,
                                b'X' => cloth[0],
                                b'x' => cloth[1],
                                b'V' => cloth[2],
                                b'v' => cloth[3],
                                b'n' => 0x353146,
                                b'J' => 0x4a5068,
                                b'j' => 0x737992,
                                b'B' => 0xffca7e,
                                b'A' => 0xd99054,
                                b'a' => 0xb4653e,
                                b'b' => 0x80402f,
                                b't' => 0x75934c,
                                b'T' => 0x3f6346,
                                b'u' => 0xb2bd62,
                                b'e' => 0xdf5441,
                                b'E' => 0xa03d38,
                                b'Y' => 0xffb135,
                                b'y' => 0xf68928,
                                b'G' => 0xffdd78,
                                b'g' => 0xc88025,
                                b':' | b'~' | b'^' => {
                                    image[(x as usize, y as usize)] = match pixel {
                                        b'~' => Color32::from_white_alpha(180),
                                        b'^' => Color32::from_white_alpha(105),
                                        _ => Color32::from_rgba_unmultiplied(93, 55, 32, 42),
                                    };
                                    continue;
                                }
                                _ => continue,
                            };
                            image[(x as usize, y as usize)] =
                                Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
                        }
                    }
                }
            }
            let image = Arc::new(image);
            let (texture, previous) = state.picture.get_or_insert_with(|| {
                (
                    ctx.load_texture("Coffee table", image.clone(), TextureOptions::NEAREST),
                    image.clone(),
                )
            });
            if *previous != image {
                texture.set(image.clone(), TextureOptions::NEAREST);
                *previous = image;
            }
            p.image(
                texture.id(),
                Rect::from_min_max(start, end),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );

            for side in 0..2 {
                let current = side == speaker;
                if !current && state.turn == 0 && !cheering {
                    continue;
                }
                let words = if cheering {
                    "YAAAAAY!!"
                } else if current {
                    line
                } else {
                    CONVERSATIONS[state.story][state.turn - 1]
                };
                let font = if cheering {
                    FontId::new(
                        if folded { 13. } else { 18. },
                        FontFamily::Name("Strong".into()),
                    )
                } else {
                    FontId::new(
                        if width < 380. { 14. } else { 15. },
                        FontFamily::Name("Medium".into()),
                    )
                };
                let mut job = LayoutJob::default();
                job.wrap.max_width = width / 2. - 32.;
                let writing = current && animate && !cheering && t < typing && !state.paused;
                for (n, ch) in words.chars().enumerate() {
                    let alpha = if writing {
                        (1. + t / 0.11 - n as f32).clamp(0., 1.)
                    } else {
                        1.
                    };
                    let color = if cheering {
                        Color32::from_rgb(140, 64, 24)
                    } else {
                        BROWN
                    };
                    job.append(
                        ch.encode_utf8(&mut [0; 4]),
                        0.,
                        TextFormat {
                            font_id: font.clone(),
                            color: color.gamma_multiply(alpha),
                            ..Default::default()
                        },
                    );
                }
                let text = p.layout_job(job);
                let size = (text.size() + vec2(26., 18.)).max(vec2(86., 0.));
                let left = if side == 0 {
                    start.x
                } else {
                    corner.x - size.x
                };
                let bubble = Rect::from_min_size(pos2(left, start.y - size.y - 15.), size);
                let fill = if cheering {
                    Color32::from_rgb(255, 241, 190)
                } else if current {
                    Color32::from_rgb(255, 247, 230)
                } else {
                    Color32::from_rgb(243, 233, 212)
                };
                let shadow = epaint::Shadow {
                    offset: [0, 4],
                    blur: 12,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(98, 55, 25, 31),
                };
                p.add(shadow.as_shape(bubble, 15));
                p.rect_filled(bubble, 15, fill);
                let dir = if side == 0 { 1. } else { -1. };
                let tip = pos2(
                    if side == 0 {
                        start.x + 25. * unit
                    } else {
                        corner.x - 25. * unit
                    },
                    bubble.bottom() + 11.,
                );
                p.add(Shape::convex_polygon(
                    vec![
                        tip,
                        tip + vec2(-5. * dir, -14.),
                        tip + vec2(13. * dir, -14.),
                    ],
                    fill,
                    Stroke::NONE,
                ));
                p.galley(bubble.min + vec2(13., 9.), text, BROWN);
                if !cheering {
                    let mut area = bubble;
                    if current && state.paused {
                        area.max.y += 10.;
                    }
                    let hit = ui
                        .interact(area, id.with(side), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(if state.paused {
                            "Resume conversation"
                        } else {
                            "Pause conversation"
                        });
                    if hit.clicked() && live {
                        state.paused = !state.paused;
                        state.elapsed = state.elapsed.max(typing);
                        state.clock = None;
                        ctx.request_repaint();
                    }
                    if current && state.paused {
                        let pos = bubble.right_bottom() - vec2(12., 0.);
                        p.rect_filled(Rect::from_center_size(pos, Vec2::splat(20.)), 10, ink);
                        p.add(Shape::convex_polygon(
                            vec![
                                pos + vec2(-2., -4.),
                                pos + vec2(4., 0.),
                                pos + vec2(-2., 4.),
                            ],
                            CREAM,
                            Stroke::NONE,
                        ));
                    }
                }
            }
        }
        let place = Rect::from_center_size(area.center(), size * (1. - press * 0.035));
        p.add(
            epaint::Shadow {
                offset: [0, 3],
                blur: 9,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(75, 36, 10, 62),
            }
            .as_shape(place, 19),
        );
        if glow > 0. {
            p.add(
                epaint::Shadow {
                    offset: [0, 0],
                    blur: 25,
                    spread: 6,
                    color: Color32::from_rgba_unmultiplied(255, 155, 33, (205. * glow) as u8),
                }
                .as_shape(place, 19),
            );
        }
        let fill =
            Color32::from_rgb(255, 235, 195).lerp_to_gamma(Color32::from_rgb(255, 207, 95), glow);
        p.rect_filled(
            place.translate(vec2(0., 2.)),
            19,
            Color32::from_rgb(129, 66, 35),
        );
        p.rect(
            place,
            19,
            fill,
            Stroke::new(1.5f32, Color32::from_rgb(150, 82, 40)),
            StrokeKind::Inside,
        );
        let icon = folded || width >= 380.;
        let x = if folded {
            place.left() + 40.
        } else {
            place.center().x - label.size().x / 2. + if icon { 12. } else { 0. }
        };
        if !folded || open > 0. {
            p.with_clip_rect(place).galley(
                pos2(x, place.center().y - label.size().y / 2.),
                label,
                ink,
            );
        }
        if icon {
            let m = pos2(x - 20., place.center().y + 1.);
            let stroke = Stroke::new(1.7f32, ink);
            p.rect_stroke(
                Rect::from_min_size(m + vec2(3., -3.), vec2(7., 7.)),
                4,
                stroke,
                StrokeKind::Middle,
            );
            p.rect(
                Rect::from_min_size(m - vec2(9., 5.), vec2(14., 12.)),
                CornerRadius {
                    nw: 1,
                    ne: 1,
                    sw: 4,
                    se: 4,
                },
                fill,
                stroke,
                StrokeKind::Middle,
            );
            for x in [-5., 0.] {
                p.add(Shape::line(
                    vec![m + vec2(x, -8.), m + vec2(x - 1.5, -10.5)],
                    stroke,
                ));
            }
        }
        response
    }
}
