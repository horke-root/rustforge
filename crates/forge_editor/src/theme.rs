//! Вид редактора: светлый и тёмный режим, размеры, цвета. Больше цвета нигде не задаются.
use bevy_egui::egui::{self, Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, TextStyle, Visuals, vec2};
use serde::{Deserialize, Serialize};

pub const AXES: [Color32; 4] = [Color32::from_rgb(232, 84, 84), Color32::from_rgb(96, 184, 84), Color32::from_rgb(76, 136, 240), Color32::from_rgb(170, 170, 170)];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Skin {
    #[default]
    Dark,
    Light,
}

pub struct Colors {
    pub good: Color32,
    pub bad: Color32,
    pub warn: Color32,
    pub accent: Color32,
    pub canvas: Color32,
    pub line: Color32,
    pub node: Color32,
    pub text: Color32,
}
pub fn colors(ui: &egui::Ui) -> Colors {
    let v = ui.visuals();
    if v.dark_mode {
        Colors { good: Color32::from_rgb(98, 190, 120), bad: Color32::from_rgb(240, 100, 90), warn: Color32::from_rgb(232, 178, 76), accent: v.selection.bg_fill, canvas: Color32::from_gray(24), line: Color32::from_gray(44), node: Color32::from_gray(48), text: Color32::from_gray(220) }
    } else {
        Colors { good: Color32::from_rgb(28, 130, 60), bad: Color32::from_rgb(196, 44, 36), warn: Color32::from_rgb(160, 100, 0), accent: v.selection.bg_fill, canvas: Color32::from_gray(238), line: Color32::from_gray(214), node: Color32::from_gray(252), text: Color32::from_gray(30) }
    }
}

/// Цвета линий на графиках. Порядок постоянный и проверен на различимость при цветовой слепоте на обоих фонах.
/// Больше восьми линий на одно поле не ставят.
pub fn series(ui: &egui::Ui, n: usize) -> Color32 {
    const LIGHT: [u32; 8] = [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647];
    const DARK: [u32; 8] = [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263];
    let c = (if ui.visuals().dark_mode { DARK } else { LIGHT })[n.min(7)];
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Стрелки и редкие значки есть только в моноширинном шрифте: он и подхватывает недостающее.
pub fn fonts() -> egui::FontDefinitions {
    let mut f = egui::FontDefinitions::default();
    f.families.get_mut(&FontFamily::Proportional).unwrap().push("Hack".into());
    f
}

pub fn apply(ctx: &egui::Context, skin: Skin, scale: f32) {
    let dark = skin == Skin::Dark;
    let g = Color32::from_gray;
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    let accent = if dark { Color32::from_rgb(56, 112, 196) } else { Color32::from_rgb(64, 124, 214) };
    let (panel, sunk, line, text) = if dark { (g(37), g(27), g(58), g(214)) } else { (g(244), g(255), g(208), g(34)) };
    v.panel_fill = panel;
    v.window_fill = panel;
    v.extreme_bg_color = sunk;
    v.faint_bg_color = if dark { g(42) } else { g(236) };
    v.window_stroke = Stroke::new(1.0, line);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(5);
    v.window_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if dark { 110 } else { 40 }) };
    v.popup_shadow = v.window_shadow;
    v.selection.bg_fill = accent;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = if dark { Color32::from_rgb(120, 170, 250) } else { Color32::from_rgb(30, 90, 190) };
    v.override_text_color = None;
    v.weak_text_color = Some(if dark { g(146) } else { g(104) });
    v.slider_trailing_fill = true;
    for (w, bg) in [(&mut v.widgets.inactive, if dark { g(56) } else { g(228) }), (&mut v.widgets.hovered, if dark { g(70) } else { g(218) }), (&mut v.widgets.active, if dark { g(84) } else { g(204) }), (&mut v.widgets.open, if dark { g(62) } else { g(222) })] {
        (w.bg_fill, w.weak_bg_fill) = (bg, bg);
        w.fg_stroke = Stroke::new(1.0, if dark { g(228) } else { g(24) });
        w.bg_stroke = Stroke::NONE;
        w.corner_radius = CornerRadius::same(4);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        s.visuals = v.clone();
        s.spacing.item_spacing = vec2(6.0, 4.0);
        s.spacing.button_padding = vec2(8.0, 3.0);
        s.spacing.interact_size.y = 21.0;
        s.spacing.indent = 14.0;
        s.interaction.selectable_labels = false;
        s.text_styles = [(TextStyle::Small, 10.5), (TextStyle::Body, 13.0), (TextStyle::Button, 13.0), (TextStyle::Heading, 16.0)].map(|(t, n)| (t, FontId::new(n, FontFamily::Proportional))).into_iter().chain([(TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace))]).collect();
    });
    ctx.set_zoom_factor(scale);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_sign_in_the_editor_has_a_picture() {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let have = ctx.fonts_mut(|x| x.fonts.font(&FontFamily::Proportional).characters().clone());
        let mut bad = vec![];
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let t = std::fs::read_to_string(f.path()).unwrap();
            for c in t.chars().filter(|c| !c.is_ascii() && !c.is_alphabetic()) {
                let ok = have.contains_key(&c);
                if !ok && !bad.contains(&c) { bad.push(c) }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }
}
