//! Piece artwork: a font-glyph set plus SVG piece sets (see assets/pieces/LICENSES.md),
//! rasterized to textures at the exact on-screen size so they stay sharp.

use std::collections::HashMap;

use macroquad::prelude::*;
use resvg::{tiny_skia, usvg};

use crate::position::{Color as Side, Kind, Piece};

pub struct PieceSet {
    /// Stable identifier used in the settings file.
    pub id: &'static str,
    pub name: &'static str,
    svgs: Option<[&'static [u8]; 12]>,
}

/// Embed the 12 SVGs of a set (order: white P N B R Q K, then black).
macro_rules! svg_set {
    ($dir:literal) => {
        Some([
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/wP.svg")) as &[u8],
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/wN.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/wB.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/wR.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/wQ.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/wK.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/bP.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/bN.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/bB.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/bR.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/bQ.svg")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pieces/", $dir, "/bK.svg")),
        ])
    };
}

pub const PIECE_SETS: [PieceSet; 7] = [
    PieceSet { id: "staunty", name: "Staunty", svgs: svg_set!("staunty") },
    PieceSet { id: "cburnett", name: "Cburnett", svgs: svg_set!("cburnett") },
    PieceSet { id: "california", name: "California", svgs: svg_set!("california") },
    PieceSet { id: "maestro", name: "Maestro", svgs: svg_set!("maestro") },
    PieceSet { id: "merida", name: "Merida", svgs: svg_set!("merida") },
    PieceSet { id: "chessnut", name: "Chessnut", svgs: svg_set!("chessnut") },
    PieceSet { id: "glyphs", name: "Symbols", svgs: None },
];

fn piece_index(p: Piece) -> usize {
    let color = if p.color == Side::White { 0 } else { 6 };
    let kind = match p.kind {
        Kind::Pawn => 0,
        Kind::Knight => 1,
        Kind::Bishop => 2,
        Kind::Rook => 3,
        Kind::Queen => 4,
        Kind::King => 5,
    };
    color + kind
}

/// How much of the square a piece image fills.
const SVG_FILL: f32 = 0.94;

pub struct PieceArt {
    glyph_font: Option<Font>,
    /// Parsed SVG trees per set (None if a set failed to parse).
    trees: HashMap<usize, Option<Vec<usvg::Tree>>>,
    /// Rasterized textures per (set, pixel size).
    textures: HashMap<(usize, u32), Vec<Texture2D>>,
}

impl PieceArt {
    pub fn new(glyph_font: Option<Font>) -> PieceArt {
        PieceArt { glyph_font, trees: HashMap::new(), textures: HashMap::new() }
    }

    fn trees(&mut self, set: usize) -> Option<&Vec<usvg::Tree>> {
        self.trees
            .entry(set)
            .or_insert_with(|| {
                let svgs = PIECE_SETS.get(set)?.svgs?;
                let opt = usvg::Options::default();
                svgs.iter().map(|data| usvg::Tree::from_data(data, &opt).ok()).collect()
            })
            .as_ref()
    }

    fn textures(&mut self, set: usize, px: u32) -> Option<&Vec<Texture2D>> {
        if !self.textures.contains_key(&(set, px)) {
            let textures: Vec<Texture2D> = self.trees(set)?.iter().map(|t| rasterize(t, px)).collect();
            if self.textures.len() > 48 {
                self.textures.clear(); // window was resized many times; drop stale sizes
            }
            self.textures.insert((set, px), textures);
        }
        self.textures.get(&(set, px))
    }

    /// Draw `piece` centered at (cx, cy) in a square of `size` logical pixels.
    pub fn draw(&mut self, set: usize, piece: Piece, cx: f32, cy: f32, size: f32) {
        let draw_size = size * SVG_FILL;
        // Rasterize at physical resolution, rounded up so small size changes reuse textures.
        let physical = draw_size * screen_dpi_scale();
        let px = ((physical / 8.0).ceil() * 8.0).clamp(16.0, 1024.0) as u32;
        if let Some(textures) = self.textures(set, px) {
            draw_texture_ex(
                &textures[piece_index(piece)],
                cx - draw_size / 2.0,
                cy - draw_size / 2.0,
                WHITE,
                DrawTextureParams { dest_size: Some(vec2(draw_size, draw_size)), ..Default::default() },
            );
        } else {
            self.draw_glyph(piece, cx, cy, size);
        }
    }

    fn draw_glyph(&self, piece: Piece, cx: f32, cy: f32, size: f32) {
        if let Some(font) = &self.glyph_font {
            let (solid, outline) = match piece.kind {
                Kind::King => ("\u{265A}", "\u{2654}"),
                Kind::Queen => ("\u{265B}", "\u{2655}"),
                Kind::Rook => ("\u{265C}", "\u{2656}"),
                Kind::Bishop => ("\u{265D}", "\u{2657}"),
                Kind::Knight => ("\u{265E}", "\u{2658}"),
                Kind::Pawn => ("\u{265F}", "\u{2659}"),
            };
            let font_size = (size * 0.86).round() as u16;
            let dims = measure_text(solid, Some(font), font_size, 1.0);
            let x = cx - dims.width / 2.0;
            let y = cy - dims.height / 2.0 + dims.offset_y;
            let params = |color| TextParams { font: Some(font), font_size, color, ..Default::default() };
            // A filled glyph gives the body color; the outline glyph on top gives crisp edges.
            let (fill, edge) = match piece.color {
                Side::White => (Color::new(0.99, 0.98, 0.95, 1.0), Color::new(0.1, 0.1, 0.1, 1.0)),
                Side::Black => (Color::new(0.13, 0.13, 0.14, 1.0), Color::new(0.05, 0.05, 0.05, 1.0)),
            };
            draw_text_ex(solid, x, y, params(fill));
            draw_text_ex(outline, x, y, params(edge));
        } else {
            // Last resort: a disc with a letter.
            let (fill, ink) = match piece.color {
                Side::White => (WHITE, BLACK),
                Side::Black => (Color::new(0.15, 0.15, 0.15, 1.0), WHITE),
            };
            draw_circle(cx, cy, size * 0.36, fill);
            draw_circle_lines(cx, cy, size * 0.36, size * 0.03, BLACK);
            let letter = piece.kind.letter().to_string();
            let fs = (size * 0.45) as u16;
            let d = measure_text(&letter, None, fs, 1.0);
            draw_text(&letter, cx - d.width / 2.0, cy + d.offset_y / 2.0 - d.height / 4.0, fs as f32, ink);
        }
    }
}

fn rasterize(tree: &usvg::Tree, px: u32) -> Texture2D {
    let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("non-zero pixmap");
    let size = tree.size();
    let scale = px as f32 / size.width().max(size.height());
    let tx = (px as f32 - size.width() * scale) / 2.0;
    let ty = (px as f32 - size.height() * scale) / 2.0;
    resvg::render(tree, tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, tx, ty), &mut pixmap.as_mut());
    // tiny-skia stores premultiplied alpha; macroquad blends straight alpha.
    let mut bytes = Vec::with_capacity((px * px * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        bytes.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    let texture = Texture2D::from_rgba8(px as u16, px as u16, &bytes);
    texture.set_filter(FilterMode::Linear);
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_svg_parses() {
        let opt = usvg::Options::default();
        for set in &PIECE_SETS {
            if let Some(svgs) = set.svgs {
                for (i, data) in svgs.iter().enumerate() {
                    let tree = usvg::Tree::from_data(data, &opt).unwrap_or_else(|e| panic!("{} #{i}: {e}", set.id));
                    assert!(tree.size().width() > 0.0);
                }
            }
        }
    }
}
