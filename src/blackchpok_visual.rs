//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-VISUAL; STATE=IMPLEMENTED_UNVERIFIED
//! BLACKCHPOK_AI: PURPOSE=Preserve original icon and visual primitives.
//! BLACKCHPOK_AI: INVARIANT=Rendering only; do not add network, wallet or filesystem authority.
//! BLACKCHPOK_AI: HANDOFF=docs/blackchpok_handoff.md
//! Presentation primitives extracted from STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8.
//! No process, filesystem, network, wallet or migration dependencies.
use eframe::egui;

pub(crate) fn blackchpok_atom_icon() -> egui::IconData {
    const BLACKCHPOK_ICON_SIZE: usize = 128;
    let mut rgba = Vec::with_capacity(BLACKCHPOK_ICON_SIZE * BLACKCHPOK_ICON_SIZE * 4);
    let colors = [[86, 240, 178], [107, 198, 255], [193, 150, 255]];
    let axes = [(0_f32, 1_f32), (0.8660254, -0.5), (0.8660254, 0.5)];
    for j in 0..BLACKCHPOK_ICON_SIZE {
        for i in 0..BLACKCHPOK_ICON_SIZE {
            let mut rgb = [0_u32; 3];
            let mut count = 0_u32;
            for sub in 0..4 {
                let x = (i as f32 + 0.25 + 0.5 * (sub % 2) as f32) * 2. / BLACKCHPOK_ICON_SIZE as f32 - 1.;
                let y = (j as f32 + 0.25 + 0.5 * (sub / 2) as f32) * 2. / BLACKCHPOK_ICON_SIZE as f32 - 1.;
                let r = x * x + y * y;
                if r > 1. {
                    continue;
                }
                let mut color = [10, 16, 27];
                for (k, (c, s)) in axes.iter().copied().enumerate() {
                    let u = x * c + y * s;
                    let v = y * c - x * s;
                    let dist = ((u / 0.93).powi(2) + (v / 0.404).powi(2)).sqrt();
                    if (dist - 1.).abs() < 0.065 {
                        color = colors[k];
                    }
                    let side = if k == 2 { -1. } else { 1. };
                    if (u - side * 0.815).powi(2) + (v - 0.195).powi(2) < 0.0064 {
                        color = colors[k];
                    }
                }
                if r < 0.135 {
                    color = [12, 19, 31];
                    let bowl = (x - 0.032).max(0.).powi(2) + (y.abs() - 0.109).powi(2);
                    if (-0.158..=-0.065).contains(&x) && y.abs() <= 0.258
                        || x >= -0.066 && (0.004..=0.0222).contains(&bowl)
                    {
                        color = [240, 255, 249];
                    }
                }
                for k in 0..3 {
                    rgb[k] += color[k];
                }
                count += 1;
            }
            rgba.extend(rgb.map(|n| (n / count.max(1)) as u8));
            rgba.push((count * 255 / 4) as u8);
        }
    }
    egui::IconData {
        rgba,
        width: BLACKCHPOK_ICON_SIZE as u32,
        height: BLACKCHPOK_ICON_SIZE as u32,
    }
}

pub(crate) fn blackchpok_emblem(ui: &mut egui::Ui, size: f32, progress: f32) {
    let id = egui::Id::new("blackchpok-atom");
    let texture = ui
        .ctx()
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let icon = blackchpok_atom_icon();
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let tex = ui
                .ctx()
                .load_texture("CHPOK", pixels, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, tex.clone()));
            tex
        });
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
    ui.painter().image(
        texture.id(),
        rect.shrink(size * 0.18 * (1. - progress)),
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        egui::Color32::WHITE,
    );
}

pub(crate) fn blackchpok_quick_action(ui: &mut egui::Ui, label: &str, key: &str, icon: u8, color: egui::Color32) -> bool {
    use egui::{vec2, Button, RichText, Stroke};
    let width = ui.available_width().min(332.);
    let response = ui.add_sized(
        [width, 44.],
        Button::new(RichText::new(label).size(15.)).corner_radius(9.),
    );
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("lift"), response.hovered(), 0.16);
    let rect = response.rect;
    let p = ui.painter();
    let center = rect.left_center() + vec2(24. + t * 3., 0.);
    let pos = |x, y| center + vec2(x, y);
    let stroke = Stroke::new(1.6_f32, color);
    p.rect_stroke(
        rect,
        9.,
        Stroke::new(1_f32, color.gamma_multiply(0.16 + t * 0.64)),
        egui::StrokeKind::Inside,
    );
    match icon {
        0 => {
            p.rect_stroke(
                egui::Rect::from_center_size(center, vec2(14., 17.)),
                2.,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment([pos(-3., 0.), pos(3., 0.)], stroke);
            p.line_segment([pos(0., -3.), pos(0., 3.)], stroke);
        }
        1 => {
            p.add(egui::Shape::closed_line(
                vec![
                    pos(-9., -7.),
                    pos(-2., -7.),
                    pos(1., -4.),
                    pos(9., -4.),
                    pos(9., 7.),
                    pos(-9., 7.),
                ],
                stroke,
            ));
            p.line_segment([pos(-9., -1.), pos(9., -1.)], stroke);
        }
        _ => {
            p.circle_stroke(pos(-2., -2.), 6., stroke);
            p.line_segment([pos(2., 2.), pos(8., 8.)], stroke);
        }
    }
    if width > 280. {
        p.text(
            rect.right_center() - vec2(14., 0.),
            egui::Align2::RIGHT_CENTER,
            key,
            egui::FontId::monospace(12.),
            ui.visuals().weak_text_color(),
        );
    }
    response.clicked()
}

pub(crate) fn blackchpok_panel_icon(
    ui: &mut egui::Ui,
    kind: usize,
    name: &str,
    shown: bool,
    accent: egui::Color32,
) -> bool {
    let response = ui
        .add_sized([31., 29.], egui::Button::selectable(shown, ""))
        .on_hover_text(name);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, shown, name));
    let p = ui.painter();
    let color = if shown || response.hovered() { accent } else { ui.visuals().text_color() };
    blackchpok_draw_icon(p,response.rect.center(),kind,color);
    response.clicked()
}
pub(crate) fn blackchpok_draw_icon(p:&egui::Painter,center:egui::Pos2,kind:usize,color:egui::Color32){
    use egui::{vec2,Rect,Shape,Stroke};
    let xy=|x,y|center+vec2(x,y);
    let stroke = Stroke::new(1.4_f32, color);
    let outline = |w, h| {
        p.rect_stroke(
            Rect::from_center_size(center, vec2(w, h)),
            2.,
            stroke,
            egui::StrokeKind::Inside,
        );
    };
    let line = |a, b| {
        p.line_segment([a, b], stroke);
    };
    match kind {
        6 => {
            p.circle_stroke(xy(-2.,-2.),5.8,stroke);
            line(xy(2.,2.),xy(8.,8.));
        }
        7 => {
            for (x,y) in [(-6.,-6.),(6.,-6.),(-6.,6.),(6.,6.)] {
                p.circle_stroke(xy(x,y),2.4,stroke);
            }
            line(xy(-3.,-6.),xy(3.,-6.));
            line(xy(-6.,-3.),xy(-6.,3.));
        }
        8 => {
            outline(18.,14.);
            line(xy(0.,-7.),xy(0.,-11.));
            for x in [-4.,4.]{p.circle_filled(xy(x,-1.),1.2,color);}
            line(xy(-3.,4.),xy(3.,4.));
        }
        0 => {
            outline(17., 15.);
            line(xy(-3., -7.), xy(-3., 7.));
        }
        1 => {
            p.add(Shape::closed_line(
                vec![
                    xy(-8., -6.),
                    xy(-2., -6.),
                    xy(1., -3.),
                    xy(8., -3.),
                    xy(8., 6.),
                    xy(-8., 6.),
                ],
                stroke,
            ));
        }
        2 => {
            outline(18., 15.);
            line(xy(-5., -3.), xy(-2., 0.));
            line(xy(-2., 0.), xy(-5., 3.));
            line(xy(0., 3.), xy(5., 3.));
        }
        3 => {
            p.add(Shape::closed_line(
                vec![
                    xy(-8., -6.),
                    xy(8., -6.),
                    xy(8., 4.),
                    xy(-1., 4.),
                    xy(-5., 8.),
                    xy(-5., 4.),
                    xy(-8., 4.),
                ],
                stroke,
            ));
            for x in [-4., 0., 4.] {
                p.circle_filled(xy(x, -1.), 1., color);
            }
        }
        4 => {
            for y in [-5., 0., 5.] {
                p.circle_filled(xy(-6., y), 1.4, color);
                line(xy(-2., y), xy(7., y));
            }
        }
        _ => {
            for side in [-1., 1.] {
                line(xy(4. * side, -5.), xy(8. * side, 0.));
                line(xy(8. * side, 0.), xy(4. * side, 5.));
            }
            line(xy(-2., 7.), xy(2., -7.));
        }
    }
}

pub(crate) fn blackchpok_language_button(ui: &mut egui::Ui, code: &str, name: &str, active: bool) -> egui::Response {
    use egui::{vec2, Color32 as C, Rect, Stroke};
    let uk = code == "uk";
    let id = if uk { "UA" } else { "EN" };
    let button = ui
        .add_sized(
            [63., 28.],
            egui::Button::selectable(active, format!("        {id}")),
        )
        .on_hover_text(name);
    button.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, active, name));
    let flag = Rect::from_center_size(button.rect.left_center() + vec2(18., 0.), vec2(22., 14.));
    let p = ui.painter().with_clip_rect(flag.intersect(ui.clip_rect()));
    if uk {
        p.rect_filled(flag, 0., C::from_rgb(0, 87, 183));
        p.rect_filled(
            Rect::from_min_max(flag.left_center(), flag.max),
            0.,
            C::from_rgb(255, 215, 0),
        );
    } else {
        p.rect_filled(flag, 0., C::from_rgb(1, 33, 105));
        for (width, col) in [(3_f32, C::WHITE), (1.15, C::from_rgb(200, 16, 46))] {
            p.line_segment(
                [flag.left_top(), flag.right_bottom()],
                Stroke::new(width, col),
            );
            p.line_segment(
                [flag.left_bottom(), flag.right_top()],
                Stroke::new(width, col),
            );
        }
        for (width, col) in [(5_f32, C::WHITE), (2.6, C::from_rgb(200, 16, 46))] {
            p.line_segment(
                [flag.left_center(), flag.right_center()],
                Stroke::new(width, col),
            );
            p.line_segment(
                [flag.center_top(), flag.center_bottom()],
                Stroke::new(width, col),
            );
        }
    }
    button
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_icon_has_complete_rgba_buffer() {
        let icon = blackchpok_atom_icon();
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
        assert!(icon.rgba.chunks_exact(4).any(|pixel| pixel[3] == 255));
        assert!(icon.rgba.chunks_exact(4).any(|pixel| pixel[3] == 0));
    }
}
