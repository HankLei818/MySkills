//! The same visual identity follows a skill or Agent from lists to evidence and reports.
use crate::{organize, palette::pal};
use eframe::egui::{Align2, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, vec2};

pub fn tile(p: &Painter, r: Rect, slug: &str) {
    let t = pal();
    let i = slug.chars().map(|c| c as usize).sum::<usize>() % 6;
    let color = [t.blue, t.violet, t.sky, t.coral, t.sea, t.warn][i];
    let mark = match organize::suggestion(slug) {
        Some("办公协作") => "file",
        Some("开发工具") => "code",
        Some("设计创作") => "spark",
        Some("自动化") => "bolt",
        Some("数据分析") => "chart",
        _ if ["verification", "test", "check"]
            .iter()
            .any(|k| slug.contains(k)) =>
        {
            "check"
        }
        _ => ["box", "layers", "file", "code", "grid", "bolt"][i],
    };
    let scale = r.width() / 32.;
    let pt = |x: f32, y: f32| r.center() + vec2(x, y) * scale;
    let st = Stroke::new((1.35 * scale).max(1.05), color);
    let path = |v: &[(f32, f32)]| {
        p.add(Shape::line(v.iter().map(|&(x, y)| pt(x, y)).collect(), st));
    };
    p.rect_filled(r, (r.width() * 0.26).round() as u8, t.blend(color, 0.11));
    match mark {
        "chart" => {
            for (x, h) in [(-6., 1.), (-2., -5.), (2., -7.), (6., -3.)] {
                path(&[(x, 6.), (x, h)]);
            }
        }
        "check" => {
            p.circle_stroke(r.center(), 7.5 * scale, st);
            path(&[(-3., 0.), (-1., 2.), (3., -2.)]);
        }
        "code" => {
            for d in [-1., 1.] {
                path(&[(4. * d, -4.), (8. * d, 0.), (4. * d, 4.)]);
            }
            path(&[(1.5, -6.), (-1.5, 6.)]);
        }
        "layers" => {
            path(&[(0., -7.), (8., -3.), (0., 1.), (-8., -3.), (0., -7.)]);
            for y in [0.5, 4.] {
                path(&[(-8., y), (0., y + 4.), (8., y)]);
            }
        }
        "grid" => {
            for x in [-4., 4.] {
                for y in [-4., 4.] {
                    p.rect_stroke(
                        Rect::from_center_size(pt(x, y), vec2(5., 5.) * scale),
                        1,
                        st,
                        StrokeKind::Middle,
                    );
                }
            }
        }
        "box" => {
            path(&[
                (-7., -4.),
                (0., -8.),
                (7., -4.),
                (7., 4.),
                (0., 8.),
                (-7., 4.),
                (-7., -4.),
                (0., 0.),
                (7., -4.),
            ]);
            path(&[(0., 0.), (0., 8.)]);
        }
        "bolt" => path(&[
            (1., -8.),
            (-6., 1.),
            (-1., 1.),
            (-2., 8.),
            (6., -2.),
            (0., -2.),
            (1., -8.),
        ]),
        "spark" => {
            path(&[
                (-1., -6.),
                (1., -1.),
                (6., 1.),
                (1., 3.),
                (-1., 8.),
                (-3., 3.),
                (-8., 1.),
                (-3., -1.),
                (-1., -6.),
            ]);
            path(&[(3., -5.), (8., -5.)]);
            path(&[(5.5, -7.5), (5.5, -2.5)]);
        }
        _ => {
            path(&[
                (-6., -8.),
                (2., -8.),
                (6., -4.),
                (6., 8.),
                (-6., 8.),
                (-6., -8.),
            ]);
            path(&[(2., -8.), (2., -4.), (6., -4.)]);
            for h in [0., 4.] {
                path(&[(-3., h), (3., h)]);
            }
        }
    }
}
pub fn agent_badge(p: &Painter, center: Pos2, name: &str) {
    let t = pal();
    let (ink, abbr) = match name {
        "Codex" => (t.text, ">"),
        "DeepSeek Harness" => (t.blue, "D"),
        "FreeHand" => (t.violet, "F"),
        "Claude Code" => (t.coral, "*"),
        "Hanako" => (t.coral, "H"),
        "Pi" => (t.sea, "π"),
        _ => (t.muted, name.get(..1).unwrap_or("·")),
    };
    p.rect_filled(
        Rect::from_center_size(center, vec2(22., 22.)),
        6,
        t.blend(ink, 0.11),
    );
    let stroke = Stroke::new(1.25_f32, ink);
    if name == "Codex" {
        p.rect_stroke(
            Rect::from_center_size(center, vec2(14., 12.)),
            2,
            stroke,
            StrokeKind::Middle,
        );
        p.add(Shape::line(
            vec![
                center + vec2(-4., -2.5),
                center + vec2(-1.5, 0.),
                center + vec2(-4., 2.5),
            ],
            stroke,
        ));
        p.line_segment([center + vec2(0., 2.5), center + vec2(4., 2.5)], stroke);
    } else if name == "Claude Code" {
        for i in 0..6 {
            let a = i as f32 * std::f32::consts::PI / 6.;
            let d = vec2(a.cos(), a.sin()) * 7.;
            p.line_segment([center - d, center + d], stroke);
        }
    } else {
        p.text(
            center,
            Align2::CENTER_CENTER,
            abbr,
            FontId::proportional(13.),
            ink,
        );
    }
}
