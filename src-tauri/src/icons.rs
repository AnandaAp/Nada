//! Nada 2.0 icon pack (MIT, `docs/designs/stitch-v2/html/NadaIconPack.html`).
//!
//! The pack is authored as 24x24 SVG (2px round stroke). To stay 100% Rust with no
//! rasteriser dependency, each icon is described by a few tiny primitives
//! (`p` path, `l` line, `pl` polyline, `pg*` polygon, `c*` circle, `r*` rect) that are
//! flattened once into polylines and painted with `egui` shapes at any size / rotation.

use std::sync::OnceLock;

use egui::{Color32, Painter, Pos2, Shape, Stroke, Vec2};

/// Order MUST match [`ALL`] (checked by a unit test): the discriminant indexes the cache.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PackIcon {
    Play,
    Pause,
    Prev,
    Next,
    Shuffle,
    Repeat,
    RepeatOne,
    Lyrics,
    Home,
    Search,
    Library,
    Queue,
    Expand,
    Collapse,
    Back,
    Refresh,
    Video,
    Volume,
    Muted,
    Pip,
    Fullscreen,
    Device,
    Favorite,
    AddQueue,
    AddPlaylist,
    Download,
    Share,
    More,
    Profile,
    Settings,
}

pub const ALL: [PackIcon; 30] = [
    PackIcon::Play,
    PackIcon::Pause,
    PackIcon::Prev,
    PackIcon::Next,
    PackIcon::Shuffle,
    PackIcon::Repeat,
    PackIcon::RepeatOne,
    PackIcon::Lyrics,
    PackIcon::Home,
    PackIcon::Search,
    PackIcon::Library,
    PackIcon::Queue,
    PackIcon::Expand,
    PackIcon::Collapse,
    PackIcon::Back,
    PackIcon::Refresh,
    PackIcon::Video,
    PackIcon::Volume,
    PackIcon::Muted,
    PackIcon::Pip,
    PackIcon::Fullscreen,
    PackIcon::Device,
    PackIcon::Favorite,
    PackIcon::AddQueue,
    PackIcon::AddPlaylist,
    PackIcon::Download,
    PackIcon::Share,
    PackIcon::More,
    PackIcon::Profile,
    PackIcon::Settings,
];

const GEAR: &str = "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.09a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.09a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z";

/// Source lines per icon. `pf` filled path, `p` stroked path, `l` line, `pl` polyline,
/// `pg` stroked polygon, `pgf` filled polygon, `pgs` filled + stroked polygon,
/// `c`/`cf` circle (stroked / filled), `r`/`rf` rect `x y w h rx`.
fn source(icon: PackIcon) -> Vec<String> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    match icon {
        PackIcon::Play => s(&["pf M7.5 4.86a1.25 1.25 0 0 1 1.9-.1l10.2 7.14a1.25 1.25 0 0 1 0 2.04L9.4 21.08a1.25 1.25 0 0 1-1.9-1.02V4.86Z"]),
        PackIcon::Pause => s(&["rf 6 4 4.5 16 1.5", "rf 13.5 4 4.5 16 1.5"]),
        PackIcon::Prev => s(&["l 5 5 5 19", "pgs 19 5 9 12 19 19"]),
        PackIcon::Next => s(&["pgs 5 5 15 12 5 19", "l 19 5 19 19"]),
        PackIcon::Shuffle => s(&[
            "pl 16 3 21 3 21 8",
            "l 4 20 21 3",
            "pl 21 16 21 21 16 21",
            "l 15 15 21 21",
            "l 4 4 9 9",
        ]),
        PackIcon::Repeat => s(&[
            "pl 17 2 21 6 17 10",
            "p M3 11V9a4 4 0 0 1 4-4h14",
            "pl 7 22 3 18 7 14",
            "p M21 13v2a4 4 0 0 1-4 4H3",
        ]),
        PackIcon::RepeatOne => s(&[
            "pl 17 2 21 6 17 10",
            "p M3 11V9a4 4 0 0 1 4-4h14",
            "pl 7 22 3 18 7 14",
            "p M21 13v2a4 4 0 0 1-4 4H3",
            "p M11.5 10l1.5-1v6",
        ]),
        PackIcon::Lyrics => s(&[
            "p M12 2a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z",
            "p M19 10v1a7 7 0 0 1-14 0v-1",
            "l 12 18 12 22",
            "l 8 22 16 22",
        ]),
        PackIcon::Home => s(&[
            "p m3 10 9-7 9 7v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-9Z",
            "p M9 21V12h6v9",
        ]),
        PackIcon::Search => s(&["c 11 11 7", "l 20 20 16.2 16.2"]),
        PackIcon::Library => s(&[
            "p M4 19V5a2 2 0 0 1 2-2h13v18H6a2 2 0 0 1-2-2Z",
            "p M4 17h15",
            "c 11.5 9.5 2",
        ]),
        PackIcon::Queue => s(&[
            "l 9 6 20 6",
            "l 9 12 20 12",
            "l 9 18 20 18",
            "cf 4.5 6 1.2",
            "cf 4.5 12 1.2",
            "cf 4.5 18 1.2",
        ]),
        PackIcon::Expand => s(&[
            "pl 15 3 21 3 21 9",
            "pl 9 21 3 21 3 15",
            "l 21 3 14 10",
            "l 3 21 10 14",
        ]),
        PackIcon::Collapse => s(&[
            "pl 4 14 10 14 10 20",
            "pl 20 10 14 10 14 4",
            "l 14 10 21 3",
            "l 3 21 10 14",
        ]),
        PackIcon::Back => s(&["pl 15 18 9 12 15 6"]),
        PackIcon::Refresh => s(&["p M21 12a9 9 0 1 1-2.64-6.36", "pl 21 3 21 9 15 9"]),
        PackIcon::Video => s(&["r 2 5 20 14 3", "pgf 10 9 16 12 10 15"]),
        PackIcon::Volume => s(&[
            "pg 11 5 6 9 2 9 2 15 6 15 11 19",
            "p M15.54 8.46a5 5 0 0 1 0 7.07",
            "p M19.07 4.93a10 10 0 0 1 0 14.14",
        ]),
        PackIcon::Muted => s(&[
            "pg 11 5 6 9 2 9 2 15 6 15 11 19",
            "l 22 9 16 15",
            "l 16 9 22 15",
        ]),
        PackIcon::Pip => s(&["r 2 4 20 16 2.5", "rf 12 11 7 6 1.2"]),
        PackIcon::Fullscreen => s(&[
            "p M8 3H5a2 2 0 0 0-2 2v3",
            "p M21 8V5a2 2 0 0 0-2-2h-3",
            "p M3 16v3a2 2 0 0 0 2 2h3",
            "p M16 21h3a2 2 0 0 0 2-2v-3",
        ]),
        PackIcon::Device => s(&[
            "p M2 8V6a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-6",
            "p M2 12a8 8 0 0 1 8 8",
            "p M2 16a4 4 0 0 1 4 4",
            "cf 2.5 19.5 0.8",
        ]),
        PackIcon::Favorite => s(&["p M12 20.5s-7.5-4.7-9.2-9.1C1.7 8.4 3.6 5 6.8 5c1.9 0 3.6 1 4.6 2.5h1.2C13.6 6 15.3 5 17.2 5c3.2 0 5.1 3.4 4 6.4-1.7 4.4-9.2 9.1-9.2 9.1Z"]),
        PackIcon::AddQueue => s(&[
            "l 3 6 17 6",
            "l 3 12 13 12",
            "l 3 18 11 18",
            "l 18 13 18 21",
            "l 14 17 22 17",
        ]),
        PackIcon::AddPlaylist => s(&["c 12 12 9", "l 12 8 12 16", "l 8 12 16 12"]),
        PackIcon::Download => s(&["p M12 4v11", "pl 7 11 12 16 17 11", "p M4 19h16"]),
        PackIcon::Share => s(&[
            "c 18 5 2.5",
            "c 6 12 2.5",
            "c 18 19 2.5",
            "l 8.3 13.2 15.7 17.8",
            "l 15.7 6.2 8.3 10.8",
        ]),
        PackIcon::More => s(&["cf 5.5 12 1.8", "cf 12 12 1.8", "cf 18.5 12 1.8"]),
        PackIcon::Profile => s(&["p M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2", "c 12 7 4"]),
        PackIcon::Settings => vec!["c 12 12 3".to_string(), format!("p {GEAR}")],
    }
}

/// One flattened drawing primitive in 24x24 icon space.
#[derive(Clone, Debug)]
struct Prim {
    pts: Vec<Pos2>,
    closed: bool,
    fill: bool,
    stroke: bool,
}

#[derive(Clone, Copy)]
enum Tok {
    Cmd(char),
    Num(f32),
}

fn tokenize(d: &str) -> Vec<Tok> {
    let b: Vec<char> = d.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() {
            out.push(Tok::Cmd(c));
            i += 1;
        } else if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() {
            let st = i;
            if c == '-' || c == '+' {
                i += 1;
            }
            let mut dot = false;
            while i < b.len() {
                let ch = b[i];
                if ch.is_ascii_digit() {
                    i += 1;
                } else if ch == '.' && !dot {
                    dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let s: String = b[st..i].iter().collect();
            if let Ok(v) = s.parse::<f32>() {
                out.push(Tok::Num(v));
            }
        } else {
            i += 1;
        }
    }
    out
}

fn angle(ux: f32, uy: f32, vx: f32, vy: f32) -> f32 {
    (ux * vy - uy * vx).atan2(ux * vx + uy * vy)
}

/// SVG elliptical arc (endpoint form) flattened into `out` (start point excluded).
#[allow(clippy::too_many_arguments)]
fn flatten_arc(
    out: &mut Vec<Pos2>,
    (x0, y0): (f32, f32),
    rx: f32,
    ry: f32,
    rot_deg: f32,
    large: bool,
    sweep: bool,
    (x1, y1): (f32, f32),
) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || (x0 == x1 && y0 == y1) {
        out.push(Pos2::new(x1, y1));
        return;
    }
    let (sn, cs) = rot_deg.to_radians().sin_cos();
    let (dx, dy) = ((x0 - x1) / 2.0, (y0 - y1) / 2.0);
    let x1p = cs * dx + sn * dy;
    let y1p = -sn * dx + cs * dy;
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let k = lam.sqrt();
        rx *= k;
        ry *= k;
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut coef = (num / den).max(0.0).sqrt();
    if large == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = cs * cxp - sn * cyp + (x0 + x1) / 2.0;
    let cy = sn * cxp + cs * cyp + (y0 + y1) / 2.0;
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let th1 = angle(1.0, 0.0, ux, uy);
    let mut dth = angle(ux, uy, vx, vy);
    if !sweep && dth > 0.0 {
        dth -= std::f32::consts::TAU;
    } else if sweep && dth < 0.0 {
        dth += std::f32::consts::TAU;
    }
    let n = ((dth.abs() / (std::f32::consts::PI / 12.0)).ceil() as usize).max(2);
    for i in 1..=n {
        let t = th1 + dth * (i as f32 / n as f32);
        let (st, ct) = t.sin_cos();
        out.push(Pos2::new(
            cx + rx * ct * cs - ry * st * sn,
            cy + rx * ct * sn + ry * st * cs,
        ));
    }
}

fn flatten_cubic(out: &mut Vec<Pos2>, p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2) {
    const N: usize = 12;
    for i in 1..=N {
        let t = i as f32 / N as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0.x + 3.0 * u * u * t * p1.x + 3.0 * u * t * t * p2.x + t * t * t * p3.x;
        let y = u * u * u * p0.y + 3.0 * u * u * t * p1.y + 3.0 * u * t * t * p2.y + t * t * t * p3.y;
        out.push(Pos2::new(x, y));
    }
}

/// Parse an SVG path (`M L H V C S A Z`, absolute + relative) into polylines.
fn parse_path(d: &str) -> Vec<(Vec<Pos2>, bool)> {
    let toks = tokenize(d);
    let mut i = 0;
    let mut cmd = ' ';
    let mut subs: Vec<(Vec<Pos2>, bool)> = Vec::new();
    let mut cur: Vec<Pos2> = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<Pos2> = None;

    while i < toks.len() {
        if let Tok::Cmd(c) = toks[i] {
            cmd = c;
            i += 1;
            if c == 'Z' || c == 'z' {
                if !cur.is_empty() {
                    subs.push((std::mem::take(&mut cur), true));
                }
                x = sx;
                y = sy;
                last_ctrl = None;
                continue;
            }
        } else if cmd == ' ' {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let up = cmd.to_ascii_uppercase();
        let n = match up {
            'M' | 'L' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'S' => 4,
            'A' => 7,
            _ => break,
        };
        let nums: Option<Vec<f32>> = (0..n)
            .map(|k| match toks.get(i + k) {
                Some(Tok::Num(v)) => Some(*v),
                _ => None,
            })
            .collect();
        let Some(a) = nums else { break };
        i += n;
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };

        if up != 'M' && cur.is_empty() {
            cur.push(Pos2::new(x, y));
        }
        match up {
            'M' => {
                if !cur.is_empty() {
                    subs.push((std::mem::take(&mut cur), false));
                }
                x = ox + a[0];
                y = oy + a[1];
                sx = x;
                sy = y;
                cur.push(Pos2::new(x, y));
                cmd = if rel { 'l' } else { 'L' };
                last_ctrl = None;
            }
            'L' => {
                x = ox + a[0];
                y = oy + a[1];
                cur.push(Pos2::new(x, y));
                last_ctrl = None;
            }
            'H' => {
                x = ox + a[0];
                cur.push(Pos2::new(x, y));
                last_ctrl = None;
            }
            'V' => {
                y = oy + a[0];
                cur.push(Pos2::new(x, y));
                last_ctrl = None;
            }
            'C' => {
                let p0 = Pos2::new(x, y);
                let p1 = Pos2::new(ox + a[0], oy + a[1]);
                let p2 = Pos2::new(ox + a[2], oy + a[3]);
                let p3 = Pos2::new(ox + a[4], oy + a[5]);
                flatten_cubic(&mut cur, p0, p1, p2, p3);
                x = p3.x;
                y = p3.y;
                last_ctrl = Some(p2);
            }
            'S' => {
                let p0 = Pos2::new(x, y);
                let p1 = match last_ctrl {
                    Some(c) => Pos2::new(2.0 * x - c.x, 2.0 * y - c.y),
                    None => p0,
                };
                let p2 = Pos2::new(ox + a[0], oy + a[1]);
                let p3 = Pos2::new(ox + a[2], oy + a[3]);
                flatten_cubic(&mut cur, p0, p1, p2, p3);
                x = p3.x;
                y = p3.y;
                last_ctrl = Some(p2);
            }
            'A' => {
                let end = (ox + a[5], oy + a[6]);
                flatten_arc(&mut cur, (x, y), a[0], a[1], a[2], a[3] != 0.0, a[4] != 0.0, end);
                x = end.0;
                y = end.1;
                last_ctrl = None;
            }
            _ => break,
        }
    }
    if !cur.is_empty() {
        subs.push((cur, false));
    }
    subs
}

fn circle_pts(cx: f32, cy: f32, r: f32) -> Vec<Pos2> {
    (0..32)
        .map(|k| {
            let a = std::f32::consts::TAU * (k as f32 / 32.0);
            Pos2::new(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

fn rect_pts(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<Pos2> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let mut out = Vec::new();
    // Corner centres + start angle (degrees), clockwise from top-left.
    let corners = [
        (x + r, y + r, 180.0f32),
        (x + w - r, y + r, 270.0),
        (x + w - r, y + h - r, 0.0),
        (x + r, y + h - r, 90.0),
    ];
    for (cx, cy, start) in corners {
        for k in 0..=4 {
            let a = (start + 90.0 * (k as f32 / 4.0)).to_radians();
            out.push(Pos2::new(cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    out
}

fn nums(parts: &[&str]) -> Vec<f32> {
    parts.iter().filter_map(|p| p.parse::<f32>().ok()).collect()
}

fn pairs(v: &[f32]) -> Vec<Pos2> {
    v.chunks_exact(2).map(|c| Pos2::new(c[0], c[1])).collect()
}

fn build(icon: PackIcon) -> Vec<Prim> {
    let mut out = Vec::new();
    for line in source(icon) {
        let (op, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        match op {
            "p" | "pf" => {
                for (pts, closed) in parse_path(rest) {
                    let fill = op == "pf";
                    out.push(Prim { pts, closed, fill, stroke: !fill });
                }
            }
            "l" | "pl" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                out.push(Prim { pts: pairs(&nums(&parts)), closed: false, fill: false, stroke: true });
            }
            "pg" | "pgf" | "pgs" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                out.push(Prim {
                    pts: pairs(&nums(&parts)),
                    closed: true,
                    fill: op != "pg",
                    stroke: op != "pgf",
                });
            }
            "c" | "cf" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                let v = nums(&parts);
                if v.len() == 3 {
                    out.push(Prim {
                        pts: circle_pts(v[0], v[1], v[2]),
                        closed: true,
                        fill: op == "cf",
                        stroke: op == "c",
                    });
                }
            }
            "r" | "rf" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                let v = nums(&parts);
                if v.len() == 5 {
                    out.push(Prim {
                        pts: rect_pts(v[0], v[1], v[2], v[3], v[4]),
                        closed: true,
                        fill: op == "rf",
                        stroke: op == "r",
                    });
                }
            }
            _ => {}
        }
    }
    out
}

fn cache() -> &'static Vec<Vec<Prim>> {
    static CACHE: OnceLock<Vec<Vec<Prim>>> = OnceLock::new();
    CACHE.get_or_init(|| ALL.iter().map(|i| build(*i)).collect())
}

/// Paint a pack icon centred at `center`, fitted to a `size`x`size` box, rotated by `rot` radians.
pub fn paint(painter: &Painter, center: Pos2, size: f32, icon: PackIcon, color: Color32, rot: f32) {
    let sc = size / 24.0;
    let (sn, cs) = rot.sin_cos();
    let map = |p: Pos2| {
        let v = Vec2::new(p.x - 12.0, p.y - 12.0) * sc;
        Pos2::new(center.x + v.x * cs - v.y * sn, center.y + v.x * sn + v.y * cs)
    };
    let width = (size / 12.0).clamp(1.4, 2.4);
    let stroke = Stroke::new(width, color);
    for prim in &cache()[icon as usize] {
        if prim.pts.len() < 2 {
            continue;
        }
        let pts: Vec<Pos2> = prim.pts.iter().map(|p| map(*p)).collect();
        if prim.fill {
            painter.add(Shape::convex_polygon(pts.clone(), color, Stroke::NONE));
        }
        if prim.stroke {
            if prim.closed {
                painter.add(Shape::closed_line(pts, stroke));
            } else {
                // Round caps (egui strokes are butt-capped).
                let (a, b) = (pts[0], pts[pts.len() - 1]);
                painter.add(Shape::line(pts, stroke));
                painter.circle_filled(a, width * 0.5, color);
                painter.circle_filled(b, width * 0.5, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_is_in_discriminant_order() {
        for (i, icon) in ALL.iter().enumerate() {
            assert_eq!(*icon as usize, i, "{icon:?} out of order in ALL");
        }
    }

    #[test]
    fn every_icon_builds_inside_the_24_box() {
        for icon in ALL {
            let prims = build(icon);
            assert!(!prims.is_empty(), "{icon:?} has no primitives");
            for p in prims {
                assert!(p.pts.len() >= 2, "{icon:?} has a degenerate primitive");
                for pt in p.pts {
                    assert!(
                        pt.x.is_finite() && pt.y.is_finite() && (-0.5..=24.5).contains(&pt.x) && (-0.5..=24.5).contains(&pt.y),
                        "{icon:?} point out of box: {pt:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn path_parser_handles_relative_arcs_and_compact_numbers() {
        let subs = parse_path("M0 0l.5.5h2v2Z");
        assert_eq!(subs.len(), 1);
        assert!(subs[0].1);
        assert_eq!(subs[0].0.last().copied(), Some(Pos2::new(2.5, 2.5)));
        let arc = parse_path("M2 12a10 10 0 0 1 20 0");
        let end = arc[0].0.last().unwrap();
        assert!((end.x - 22.0).abs() < 1e-3 && (end.y - 12.0).abs() < 1e-3);
        // Semicircle sweeping clockwise from the left passes above the centre (SVG y-down).
        assert!(arc[0].0.iter().any(|p| p.y < 3.0));
    }
}
