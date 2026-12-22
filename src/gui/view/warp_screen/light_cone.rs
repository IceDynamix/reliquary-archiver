//! A light cone's art on the warp screen, as the game's banner has it: the card, its full art
//! between two sheets of glass over a soft shadow, turned a little. The game puts it together from
//! these as it draws, so it's sharp at any size.

use rune::{El, SpringPair, SurfaceFit, Transition, el};

use super::{ART_TOP, Fit, NARROW_GAP, PAD, narrow_band, narrow_rail_foot};
use crate::gui::art::{Art, Card, CardPiece, Layer};
use crate::gui::state::Ui;

/// The share of the room the card, glass and all, may take
const ROOM: f32 = 0.94;
/// How far left each piece starts, in the card's own units, back to front: the glass and the art
/// slide in at their own speeds, and come together as they settle
const TRAVEL: [f32; 4] = [180.0, 230.0, 310.0, 400.0];
/// How soft the art is as the window's backdrop, for a light cone without a banner's own
const BACKDROP_BLUR: f32 = 36.0;

/// Where the card goes in a window: `scale` takes its units to points, `middle` is the middle of
/// its art in the window
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placed {
    scale: f32,
    middle: [f32; 2],
}

impl Placed {
    /// The card in the middle of the art's room right of the panel, or of the band under the
    /// tickets in a narrow window, as large as fits. `wrapped` is how much lower than usual the
    /// tickets of a narrow window are
    pub fn of(card: &Card, window: [f32; 2], fit: Fit, wrapped: f32) -> Placed {
        let [width, height] = window;
        let room = if fit == Fit::Narrow {
            [0.0, narrow_rail_foot() + wrapped + NARROW_GAP, width, narrow_band(height)]
        } else {
            let left = fit.stage_from(width);
            [left, ART_TOP, width - PAD - left, height - ART_TOP - PAD]
        };
        let [x0, y0, x1, y1] = bounds(card);
        let scale = (room[2].max(1.0) / (x1 - x0)).min(room[3].max(1.0) / (y1 - y0)) * ROOM;
        // What's drawn is centered, which the glass takes a little off the art's middle
        Placed {
            scale,
            middle: [
                room[0] + room[2] / 2.0 - (x0 + x1) / 2.0 * scale,
                room[1] + room[3] / 2.0 - (y0 + y1) / 2.0 * scale,
            ],
        }
    }

    /// A piece `rect` large on the card, in the window: the box to give it before it's turned about
    /// its own middle, which is where turning the whole card about its art's takes it
    fn piece(self, card: &Card, rect: [f32; 4], angle: f32) -> [f32; 4] {
        let middle = turned(from_middle(card, [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0]), angle);
        let [w, h] = [rect[2] * self.scale, rect[3] * self.scale];
        [
            self.middle[0] + middle[0] * self.scale - w / 2.0,
            self.middle[1] + middle[1] * self.scale - h / 2.0,
            w,
            h,
        ]
    }
}

/// A point on the card, from the middle of its art
fn from_middle(card: &Card, [x, y]: [f32; 2]) -> [f32; 2] {
    [x - card.size[0] / 2.0, y - card.size[1] / 2.0]
}

/// `[x, y]` turned clockwise about the origin
fn turned([x, y]: [f32; 2], angle: f32) -> [f32; 2] {
    let (sin, cos) = angle.sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

/// The box the turned card fills, its art and its glass, from the middle of its art: left, top,
/// right, bottom. Its shadow, all blur, isn't counted
fn bounds(card: &Card) -> [f32; 4] {
    let art = [0.0, 0.0, card.size[0], card.size[1]];
    let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for [x, y, w, h] in [art, card.rect(CardPiece::Back), card.rect(CardPiece::Front)] {
        for corner in [[x, y], [x + w, y], [x, y + h], [x + w, y + h]] {
            let [x, y] = turned(from_middle(card, corner), card.angle);
            out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
        }
    }
    out
}

/// The card of the light cone `item`, for the art's `stage`. Empty until all of it is there, so it
/// arrives whole
pub(super) fn card(s: &Ui, stage: El, item: u32, card: &Card, placed: Placed, springs: SpringPair) -> El {
    let Some(cache) = s.art.as_ref() else { return stage };
    // A banner's own shadow is tinted for its art, and lies where the shared one does
    let own_shadow = cache
        .with_banner(item, |banner| banner.layer(Layer::Front).is_some())
        .unwrap_or(false);
    let shadow = if own_shadow {
        Art::Layer(item, Layer::Front)
    } else {
        Art::Card(CardPiece::Shadow)
    };
    let pieces = [
        ("shadow", shadow, card.rect(CardPiece::Shadow), 0.0),
        ("back", Art::Card(CardPiece::Back), card.rect(CardPiece::Back), card.angle),
        ("art", Art::Portrait(item), [0.0, 0.0, card.size[0], card.size[1]], card.angle),
        ("front", Art::Card(CardPiece::Front), card.rect(CardPiece::Front), card.angle),
    ];
    let images = pieces.map(|(_, art, ..)| cache.get(art));
    if pieces.iter().any(|(_, art, ..)| cache.coming(*art)) || images[2].is_none() {
        return stage;
    }

    let mut stage = stage;
    for (i, ((name, _, rect, angle), image)) in pieces.into_iter().zip(images).enumerate() {
        let Some(image) = image else { continue };
        // The shadow stays upright, and is placed from the card's middle as it is
        let [x, y, w, h] = placed.piece(card, rect, angle);
        stage = stage.child(
            el().key(format!("light-cone-{item}-{name}"))
                .pin(Some(x), Some(y), None, None)
                .size(w, h)
                // The glass is stretched to the art's shape, as the game does
                .pixels_fit(image.pixels(), SurfaceFit::Stretch)
                .rotate(angle)
                .transition(
                    Transition::offset(-TRAVEL[i] * placed.scale, 0.0)
                        .combined(Transition::opacity())
                        .springs(springs),
                )
                .enter_delay(i as f32 * 0.05),
        );
    }
    stage
}

/// The light cone's art over the whole window, blurred, for the backdrop of one whose banner has
/// none: those that never had a banner
pub(super) fn backdrop(pixels: &rune::Pixels, card: &Card, [width, height]: [f32; 2]) -> El {
    // Reaching past the window by three blurs, so its edges don't fade to clear
    let over = 3.0 * BACKDROP_BLUR;
    let (w, h) = (width + 2.0 * over, height + 2.0 * over);
    let k = (w / card.size[0]).max(h / card.size[1]);
    let size = [card.size[0] * k, card.size[1] * k];
    el().pin(Some((width - size[0]) / 2.0), Some((height - size[1]) / 2.0), None, None)
        .size(size[0], size[1])
        .pixels_fit(pixels, SurfaceFit::Fill)
        .blur(BACKDROP_BLUR)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Card {
        Card::parse(&serde_json::json!({
            "art": [900, 1200], "angle": 7,
            "back": {"file": "back.jxl", "rect": [30, 20, 940, 1280]},
            "front": {"file": "front.jxl", "rect": [-70, -80, 940, 1280]},
            "shadow": {"file": "shadow.jxl", "rect": [-300, -200, 1500, 1600]},
        }))
        .unwrap()
    }

    /// The corners of `rect` on the card, in the window
    fn corners(card: &Card, placed: Placed, rect: [f32; 4]) -> [[f32; 2]; 4] {
        let [x, y, w, h] = placed.piece(card, rect, card.angle);
        let middle = [x + w / 2.0, y + h / 2.0];
        [[-w, -h], [w, -h], [-w, h], [w, h]].map(|[dx, dy]| {
            let [dx, dy] = turned([dx / 2.0, dy / 2.0], card.angle);
            [middle[0] + dx, middle[1] + dy]
        })
    }

    #[test]
    fn the_card_and_its_glass_stay_in_the_room() {
        let card = card();
        for window in [[1280.0, 800.0], [1000.0, 700.0], [2560.0, 1300.0], [540.0, 800.0]] {
            let fit = Fit::of(window[0]);
            let placed = Placed::of(&card, window, fit, 0.0);
            let (left, top, bottom) = match fit {
                Fit::Narrow => {
                    let top = narrow_rail_foot() + NARROW_GAP;
                    (0.0, top, top + narrow_band(window[1]))
                }
                _ => (fit.stage_from(window[0]), ART_TOP, window[1] - PAD),
            };
            for rect in [card.rect(CardPiece::Back), card.rect(CardPiece::Front)] {
                for [x, y] in corners(&card, placed, rect) {
                    assert!(x >= left && x <= window[0] && y >= top && y <= bottom, "{x}, {y} in {window:?}");
                }
            }
        }
    }

    #[test]
    fn the_glass_turns_with_the_art() {
        // A piece's middle is as far from the art's as it is on the card, turned by the card's angle
        let card = card();
        let placed = Placed {
            scale: 0.5,
            middle: [500.0, 400.0],
        };
        let [x, y, w, h] = placed.piece(&card, card.rect(CardPiece::Back), card.angle);
        let [dx, dy] = turned([x + w / 2.0 - 500.0, y + h / 2.0 - 400.0], -card.angle);
        // The back sheet's middle is at 500, 660 on the card, the art's at 450, 600
        assert!((dx - 25.0).abs() < 0.01 && (dy - 30.0).abs() < 0.01, "{dx}, {dy}");
    }
}
