//! Embedded assets: fonts and vector piece sets, rasterised on demand with
//! resvg at the exact pixel size needed, so pieces stay sharp on any screen.

use crate::i18n::{tr, Lang};
use chess_engine::{Color as Side, PieceKind};
use macroquad::prelude::*;
use resvg::{tiny_skia, usvg};
use std::collections::HashMap;

pub struct Fonts {
    pub title: Font,
    pub regular: Font,
    pub bold: Font,
    /// For the names of the languages in their own script, whatever the
    /// language shown (Noto Sans JP also has the characters of "中文").
    pub native: Font,
    /// The language these fonts were loaded for.
    pub lang: Lang,
}

impl Fonts {
    /// Reserve bold labels for the current item.
    pub fn label(&self, active: bool) -> &Font {
        if active {
            &self.bold
        } else {
            &self.regular
        }
    }

    /// Cinzel and Lato for the languages written in Latin letters; Noto Sans
    /// SC or JP (reduced to the characters MyChess uses, see
    /// tools/cjk_fonts.py) for Chinese and Japanese, which they lack.
    pub fn load(lang: Lang) -> Fonts {
        let load = |bytes: &[u8]| {
            let mut f = load_ttf_font_from_bytes(bytes).expect("embedded font is valid");
            f.set_filter(FilterMode::Linear);
            f
        };
        const JP_REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSansJP-Regular.otf");
        const JP_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSansJP-Bold.otf");
        const SC_REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Regular.otf");
        const SC_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Bold.otf");
        let (title, regular, bold): (&[u8], &[u8], &[u8]) = match lang {
            Lang::Zh => (SC_BOLD, SC_REGULAR, SC_BOLD),
            Lang::Ja => (JP_BOLD, JP_REGULAR, JP_BOLD),
            _ => (
                include_bytes!("../assets/fonts/Cinzel.ttf"),
                include_bytes!("../assets/fonts/Lato-Regular.ttf"),
                include_bytes!("../assets/fonts/Lato-Bold.ttf"),
            ),
        };
        Fonts {
            title: load(title),
            regular: load(regular),
            bold: load(bold),
            native: load(JP_REGULAR),
            lang,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PieceSet {
    Classic,
    Modern,
    /// Flat Staunton pieces (Chessnut set by Alexis Luengas, Apache 2.0).
    Staunton,
}

impl PieceSet {
    pub const ALL: [PieceSet; 3] = [PieceSet::Classic, PieceSet::Modern, PieceSet::Staunton];

    pub fn next(self) -> PieceSet {
        match self {
            PieceSet::Classic => PieceSet::Modern,
            PieceSet::Modern => PieceSet::Staunton,
            PieceSet::Staunton => PieceSet::Classic,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PieceSet::Classic => tr("Classiques"),
            PieceSet::Modern => tr("Modernes"),
            PieceSet::Staunton => "Staunton",
        }
    }
}

macro_rules! piece_set {
    ($dir:literal) => {
        [
            include_str!(concat!("../assets/pieces/", $dir, "/wP.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/wN.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/wB.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/wR.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/wQ.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/wK.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/bP.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/bN.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/bB.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/bR.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/bQ.svg")),
            include_str!(concat!("../assets/pieces/", $dir, "/bK.svg")),
        ]
    };
}

const CLASSIC: [&str; 12] = piece_set!("classic");
const MODERN: [&str; 12] = piece_set!("modern");
const STAUNTON: [&str; 12] = piece_set!("staunton");

fn piece_index(side: Side, kind: PieceKind) -> usize {
    side.index() * 6 + kind.index()
}

/// Parsed SVG trees plus a cache of textures per (set, piece, pixel size).
pub struct PieceArt {
    trees: HashMap<PieceSet, Vec<usvg::Tree>>,
    cache: HashMap<(PieceSet, usize, u32), Texture2D>,
}

impl PieceArt {
    pub fn load() -> PieceArt {
        let opts = usvg::Options::default();
        let parse = |sources: &[&str; 12]| {
            sources
                .iter()
                .map(|s| usvg::Tree::from_str(s, &opts).expect("embedded SVG is valid"))
                .collect::<Vec<_>>()
        };
        let mut trees = HashMap::new();
        trees.insert(PieceSet::Classic, parse(&CLASSIC));
        trees.insert(PieceSet::Modern, parse(&MODERN));
        trees.insert(PieceSet::Staunton, parse(&STAUNTON));
        PieceArt {
            trees,
            cache: HashMap::new(),
        }
    }

    /// Texture of the piece rendered at `size` x `size` pixels.
    pub fn texture(&mut self, set: PieceSet, side: Side, kind: PieceKind, size: f32) -> &Texture2D {
        let px = size.round().max(8.0) as u32;
        let idx = piece_index(side, kind);
        // Drop cached sizes that are no longer used (e.g. after a resize).
        if self.cache.len() > 120 {
            self.cache.clear();
        }
        let tree = &self.trees[&set][idx];
        self.cache
            .entry((set, idx, px))
            .or_insert_with(|| rasterize(tree, px))
    }
}

/// The opponents' portraits, rendered on demand at the size needed.
pub struct Portraits {
    trees: Vec<usvg::Tree>,
    cache: HashMap<(usize, u32), Texture2D>,
}

impl Portraits {
    pub fn load(sources: &[&str]) -> Portraits {
        let opts = usvg::Options::default();
        Portraits {
            trees: sources
                .iter()
                .map(|s| usvg::Tree::from_str(s, &opts).expect("embedded SVG is valid"))
                .collect(),
            cache: HashMap::new(),
        }
    }

    pub fn texture(&mut self, index: usize, size: f32) -> &Texture2D {
        let px = size.round().max(8.0) as u32;
        if self.cache.len() > 60 {
            self.cache.clear();
        }
        let tree = &self.trees[index];
        self.cache
            .entry((index, px))
            .or_insert_with(|| rasterize(tree, px))
    }
}

fn rasterize(tree: &usvg::Tree, px: u32) -> Texture2D {
    let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("non-zero size");
    let s = tree.size();
    let k = px as f32 / s.width().max(s.height());
    let dx = (px as f32 - s.width() * k) / 2.0;
    let dy = (px as f32 - s.height() * k) / 2.0;
    let t = tiny_skia::Transform::from_scale(k, k).post_translate(dx, dy);
    resvg::render(tree, t, &mut pixmap.as_mut());
    // tiny-skia stores premultiplied alpha; macroquad expects straight alpha.
    let mut bytes = Vec::with_capacity((px * px * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        bytes.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    let tex = Texture2D::from_rgba8(px as u16, px as u16, &bytes);
    tex.set_filter(FilterMode::Linear);
    tex
}
