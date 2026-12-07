//! 線條圖示：24 格座標、同一種筆寬，用 painter 畫，不借 Unicode 符號或表情字。
//! 從 淨機Sweep 的 icons.rs 複製後改；只留這個程式用得到的。

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use eframe::egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Search,
    /// 圖牆：四格。
    Grid,
    /// 最近：時鐘。
    Clock,
    /// 設定：齒輪（中心圓＋八道短線）。
    Settings,
    Copy,
    Edit,
    Star,
    StarFilled,
    Tag,
    Close,
    ChevronRight,
    ChevronDown,
    More,
    Restore,
    Info,
    Import,
    Folder,
    Check,
    Warning,
    Error,
    Phone,
    Keyboard,
    Pointer,
    Plus,
    Trash,
    Sort,
    Refresh,
    Upload,
    Eye,
    EyeOff,
    Cloud,
    Scan,
    Image,
}

pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height()) / 24.0;
    let o = rect.center() - vec2(12.0, 12.0) * s;
    let p = |x: f32, y: f32| o + vec2(x, y) * s;
    let st = Stroke::new(1.8 * s.max(0.75), color);
    let line = |pts: &[(f32, f32)]| {
        painter.add(Shape::line(pts.iter().map(|&(x, y)| p(x, y)).collect(), st));
    };
    let rrect = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        painter.rect_stroke(
            Rect::from_min_max(p(x0, y0), p(x1, y1)),
            CornerRadius::same((r * s) as u8),
            st,
            StrokeKind::Middle,
        );
    };
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32| {
        let n = 28;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| a0 + (a1 - a0) * i as f32 / n as f32)
            .map(|a| p(cx + r * a.cos(), cy + r * a.sin()))
            .collect();
        painter.add(Shape::line(pts, st));
    };
    let dot = |x: f32, y: f32, r: f32| {
        painter.circle_filled(p(x, y), r * s, color);
    };
    let star_points = || -> Vec<Pos2> {
        (0..10)
            .map(|i| {
                let a = -FRAC_PI_2 + PI * i as f32 / 5.0;
                let r = if i % 2 == 0 { 8.5 } else { 3.8 };
                p(12.0 + r * a.cos(), 12.6 + r * a.sin())
            })
            .collect()
    };
    match icon {
        Icon::Search => {
            arc(10.5, 10.5, 6.0, 0.0, TAU);
            line(&[(15.0, 15.0), (20.0, 20.0)]);
        }
        Icon::Grid => {
            rrect(4.0, 4.0, 10.5, 10.5, 2.0);
            rrect(13.5, 4.0, 20.0, 10.5, 2.0);
            rrect(4.0, 13.5, 10.5, 20.0, 2.0);
            rrect(13.5, 13.5, 20.0, 20.0, 2.0);
        }
        Icon::Clock => {
            arc(12.0, 12.0, 8.5, 0.0, TAU);
            line(&[(12.0, 7.5), (12.0, 12.0), (15.0, 14.0)]);
        }
        Icon::Settings => {
            arc(12.0, 12.0, 3.2, 0.0, TAU);
            for i in 0..8 {
                let a = FRAC_PI_4 * i as f32 - PI / 2.0;
                line(&[
                    (12.0 + 6.0 * a.cos(), 12.0 + 6.0 * a.sin()),
                    (12.0 + 8.5 * a.cos(), 12.0 + 8.5 * a.sin()),
                ]);
            }
        }
        Icon::Copy => {
            rrect(8.5, 8.5, 19.5, 19.5, 2.5);
            line(&[(15.5, 4.5), (6.5, 4.5), (4.5, 6.5), (4.5, 15.5)]);
        }
        Icon::Edit => {
            line(&[
                (5.0, 19.0),
                (5.5, 15.5),
                (15.5, 5.5),
                (18.5, 8.5),
                (8.5, 18.5),
                (5.0, 19.0),
            ]);
            line(&[(13.5, 7.5), (16.5, 10.5)]);
        }
        Icon::Star => {
            let mut pts = star_points();
            pts.push(pts[0]);
            painter.add(Shape::line(pts, st));
        }
        Icon::StarFilled => {
            let pts = star_points();
            for i in 0..5 {
                let tip = pts[i * 2];
                let left = pts[(i * 2 + 9) % 10];
                let right = pts[i * 2 + 1];
                painter.add(Shape::convex_polygon(
                    vec![tip, right, p(12.0, 12.6), left],
                    color,
                    Stroke::NONE,
                ));
            }
            let mut outline = pts;
            outline.push(outline[0]);
            painter.add(Shape::line(outline, st));
        }
        Icon::Tag => {
            line(&[
                (4.0, 4.0),
                (11.5, 4.0),
                (20.0, 12.5),
                (12.5, 20.0),
                (4.0, 11.5),
                (4.0, 4.0),
            ]);
            dot(8.5, 8.5, 1.4);
        }
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::ChevronRight => line(&[(9.5, 5.5), (16.0, 12.0), (9.5, 18.5)]),
        Icon::ChevronDown => line(&[(6.0, 9.5), (12.0, 15.5), (18.0, 9.5)]),
        Icon::More => {
            for y in [5.5, 12.0, 18.5] {
                dot(12.0, y, 1.7);
            }
        }
        Icon::Restore => {
            arc(12.5, 12.0, 7.5, PI * 0.95, PI * 2.75);
            line(&[(3.5, 8.5), (5.0, 12.5), (8.8, 10.8)]);
            line(&[(12.5, 8.0), (12.5, 12.0), (15.0, 13.8)]);
        }
        Icon::Info => {
            arc(12.0, 12.0, 8.5, 0.0, TAU);
            line(&[(12.0, 11.0), (12.0, 16.5)]);
            dot(12.0, 7.8, 1.2);
        }
        Icon::Import => {
            line(&[(12.0, 4.0), (12.0, 15.0)]);
            line(&[(7.5, 10.5), (12.0, 15.0), (16.5, 10.5)]);
            line(&[(4.5, 15.5), (4.5, 19.5), (19.5, 19.5), (19.5, 15.5)]);
        }
        Icon::Folder => {
            line(&[
                (3.5, 7.0),
                (3.5, 18.5),
                (20.5, 18.5),
                (20.5, 8.5),
                (11.5, 8.5),
                (9.5, 6.0),
                (3.5, 6.0),
                (3.5, 7.0),
            ]);
        }
        Icon::Check => line(&[(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)]),
        Icon::Warning => {
            line(&[(12.0, 3.5), (21.0, 19.5), (3.0, 19.5), (12.0, 3.5)]);
            line(&[(12.0, 9.5), (12.0, 14.0)]);
            dot(12.0, 16.8, 1.2);
        }
        Icon::Error => {
            arc(12.0, 12.0, 8.5, 0.0, TAU);
            line(&[(12.0, 7.5), (12.0, 13.0)]);
            dot(12.0, 16.2, 1.2);
        }
        Icon::Phone => {
            rrect(7.0, 3.0, 17.0, 21.0, 2.5);
            line(&[(10.5, 18.0), (13.5, 18.0)]);
        }
        Icon::Keyboard => {
            rrect(3.0, 6.5, 21.0, 17.5, 2.0);
            for x in [6.5, 9.5, 12.5, 15.5, 18.0] {
                dot(x, 10.0, 0.9);
            }
            line(&[(8.0, 14.0), (16.0, 14.0)]);
        }
        Icon::Pointer => line(&[
            (6.0, 4.0),
            (6.0, 19.0),
            (10.0, 15.0),
            (13.0, 21.0),
            (15.0, 20.0),
            (12.0, 14.0),
            (17.5, 14.0),
            (6.0, 4.0),
        ]),
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Trash => {
            line(&[(4.5, 6.5), (19.5, 6.5)]);
            line(&[(9.5, 6.5), (9.5, 4.0), (14.5, 4.0), (14.5, 6.5)]);
            line(&[(6.5, 6.5), (7.5, 20.0), (16.5, 20.0), (17.5, 6.5)]);
        }
        Icon::Sort => {
            line(&[(4.0, 7.0), (14.0, 7.0)]);
            line(&[(4.0, 12.0), (11.0, 12.0)]);
            line(&[(4.0, 17.0), (8.0, 17.0)]);
            line(&[(18.0, 5.0), (18.0, 19.0)]);
            line(&[(15.5, 16.5), (18.0, 19.0), (20.5, 16.5)]);
        }
        Icon::Refresh => {
            arc(12.0, 12.0, 7.5, -PI * 0.25, PI * 1.55);
            line(&[(17.5, 3.5), (17.6, 7.0), (14.0, 7.2)]);
        }
        Icon::Upload => {
            line(&[(12.0, 15.0), (12.0, 4.0)]);
            line(&[(7.5, 8.5), (12.0, 4.0), (16.5, 8.5)]);
            line(&[(4.5, 15.5), (4.5, 19.5), (19.5, 19.5), (19.5, 15.5)]);
        }
        Icon::Eye | Icon::EyeOff => {
            let top: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    (3.0 + 18.0 * t, 12.0 - 6.5 * (PI * t).sin())
                })
                .collect();
            let bottom: Vec<(f32, f32)> = top.iter().map(|&(x, y)| (x, 24.0 - y)).collect();
            line(&top);
            line(&bottom);
            arc(12.0, 12.0, 2.8, 0.0, TAU);
            if icon == Icon::EyeOff {
                line(&[(4.5, 4.5), (19.5, 19.5)]);
            }
        }
        Icon::Cloud => {
            arc(8.5, 13.5, 4.0, PI * 0.5, PI * 1.5);
            arc(13.0, 10.5, 5.0, PI * 1.0, PI * 1.95);
            arc(17.0, 14.0, 3.5, -PI * 0.5, PI * 0.5);
            line(&[(8.5, 17.5), (17.0, 17.5)]);
        }
        Icon::Scan => {
            for (x, y, dx, dy) in [
                (4.0, 4.0, 1.0, 1.0),
                (20.0, 4.0, -1.0, 1.0),
                (4.0, 20.0, 1.0, -1.0),
                (20.0, 20.0, -1.0, -1.0),
            ] {
                line(&[(x, y + 4.0 * dy), (x, y), (x + 4.0 * dx, y)]);
            }
            line(&[(8.0, 9.5), (16.0, 9.5)]);
            line(&[(8.0, 12.5), (16.0, 12.5)]);
            line(&[(8.0, 15.5), (13.0, 15.5)]);
        }
        Icon::Image => {
            rrect(3.5, 5.0, 20.5, 19.0, 2.5);
            dot(8.5, 9.5, 1.6);
            line(&[
                (4.0, 17.0),
                (10.0, 12.0),
                (14.0, 15.0),
                (16.5, 13.0),
                (20.0, 16.0),
            ]);
        }
    }
}

/// 以 `center` 為中心、邊長 `size` 的方形。
pub fn square(center: Pos2, size: f32) -> Rect {
    Rect::from_center_size(center, Vec2::splat(size))
}

/// 複製成功的打勾圈：`t` 從 0 到 1 是出現的動畫（圈放大、勾畫出來）。
pub fn check_badge(painter: &Painter, center: Pos2, radius: f32, fill: Color32, t: f32) {
    let t = t.clamp(0.0, 1.0);
    let r = radius * (0.6 + 0.4 * t);
    painter.circle(center, r, fill, Stroke::new(2.0, Color32::WHITE));
    let s = r / 12.0;
    let pts: Vec<Pos2> = [(-5.0, 0.5), (-1.5, 4.0), (5.5, -3.5)]
        .iter()
        .map(|&(x, y)| pos2(center.x + x * s, center.y + y * s))
        .collect();
    let mut left = pts.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>() * (t * 1.6).min(1.0);
    let mut drawn = vec![pts[0]];
    for w in pts.windows(2) {
        let d = w[0].distance(w[1]);
        if left >= d {
            drawn.push(w[1]);
            left -= d;
        } else {
            drawn.push(w[0] + (w[1] - w[0]) * (left / d));
            break;
        }
    }
    painter.add(Shape::line(
        drawn,
        Stroke::new(2.4 * s.max(0.8), Color32::WHITE),
    ));
}
