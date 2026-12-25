//! Интерфейс игры: панели, надписи, кнопки, полоски. Тот же список сущностей, что и у сцены.
use crate::registry::*;
use crate::{Game, Mode, Step};
use bevy::prelude::*;
use bevy::text::FontSize;
use bevy::ui::{ComputedNode, UiGlobalTransform};
use forge_core::{Field, Type};
use serde_json::Value;

#[derive(Component)]
struct Button {
    event: String,
    color: Color,
}
#[derive(Component)]
struct Bar;
#[derive(Component)]
struct Words;

pub fn plugin(app: &mut App) {
    if !dry(app) {
        // Во встроенном шрифте Bevy нет кириллицы, поэтому берём Ubuntu Light (лицензия UFL) из набора egui.
        let font = Font::from_bytes(epaint_default_fonts::UBUNTU_LIGHT.to_vec());
        let _ = app.world_mut().resource_mut::<Assets<Font>>().insert(AssetId::default(), font);
    }
    add_seen(app, "ui", "Интерфейс", "Интерфейс", "Элемент экрана. Вложенные элементы встают внутрь родителя.", vec![
        choice("kind", "Вид", &["panel", "text", "button", "image", "bar"]),
        choice("anchor", "Прижать", &["top-left", "top", "top-right", "left", "center", "right", "bottom-left", "bottom", "bottom-right", "flow"]).help("flow: внутри родителя друг за другом."),
        axes("offset", "Отступ от края", [16.0, 16.0, 0.0]),
        axes("size", "Размер", [0.0, 0.0, 0.0]).help("0: по содержимому. Отрицательное: проценты экрана."),
        Field::new("text", Type::Long).title("Текст").by("".into()),
        num("fontSize", "Размер букв", 20.0, 4.0, 400.0),
        color("color", "Цвет текста и полоски", "#FFFFFF"),
        color("background", "Фон", "#00000000"),
        color("border", "Рамка", "#00000000"),
        num("radius", "Скругление", 4.0, 0.0, 500.0),
        num("padding", "Поля", 8.0, 0.0, 500.0),
        choice("flow", "Дети", &["column", "row"]),
        num("gap", "Между детьми", 6.0, 0.0, 500.0),
        asset("image", "Картинка", "png,jpg"),
        num("value", "Заполнение полоски", 1.0, 0.0, 1.0),
        text("event", "Сообщение по нажатию").help("Скрипты получат функцию с этим именем."),
    ], set, |w, e| { w.entity_mut(e).despawn_related::<Children>().remove::<(Node, Button, BackgroundColor, BorderColor, ImageNode)>(); });
    if dry(app) { return }
    app.add_systems(Update, press.in_set(Step::Systems).run_if(crate::runs));
}

fn set(w: &mut World, e: Entity, p: &P) {
    let size = p.v3("size");
    let len = |v: f32| if v > 0.0 { px(v) } else if v < 0.0 { percent(-v) } else { auto() };
    let at = p.v3("offset");
    let anchor = p.s("anchor");
    let kind = p.s("kind");
    let mut n = Node {
        width: len(size.x),
        height: len(size.y),
        padding: UiRect::all(px(p.f("padding"))),
        border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(p.f("radius"))),
        flex_direction: if p.s("flow") == "row" { FlexDirection::Row } else { FlexDirection::Column },
        row_gap: px(p.f("gap")),
        column_gap: px(p.f("gap")),
        justify_content: if kind == "button" { JustifyContent::Center } else { JustifyContent::FlexStart },
        align_items: if kind == "button" { AlignItems::Center } else { AlignItems::FlexStart },
        ..default()
    };
    if anchor != "flow" {
        n.position_type = PositionType::Absolute;
        let (l, r, t, b) = (anchor.contains("left"), anchor.contains("right"), anchor.contains("top"), anchor.contains("bottom"));
        if l { n.left = px(at.x) } else if r { n.right = px(at.x) } else { n.justify_self = JustifySelf::Center; n.left = auto(); n.margin.left = px(if anchor == "center" { at.x - 16.0 } else { 0.0 }); }
        if t { n.top = px(at.y) } else if b { n.bottom = px(at.y) } else { n.align_self = AlignSelf::Center; }
        if !l && !r { n.align_self = if t { AlignSelf::Start } else if b { AlignSelf::End } else { AlignSelf::Center }; }
    }
    if kind == "bar" { n.padding = UiRect::all(px(0)); n.overflow = Overflow::clip(); }
    // Части, которые рисуем мы сами, убираем; вложенные элементы сцены не трогаем.
    let own: Vec<Entity> = w.get::<Children>(e).map(|c| c.iter().filter(|c| w.get::<Bar>(*c).is_some() || w.get::<Words>(*c).is_some()).collect()).unwrap_or_default();
    own.into_iter().for_each(|c| { w.despawn(c); });
    let mut x = w.entity_mut(e);
    x.remove::<(Button, ImageNode)>().insert((n, BackgroundColor(p.color("background")), BorderColor::all(p.color("border"))));
    if anchor != "flow" { x.insert(GlobalZIndex(1)); }
    let words = p.s("text");
    if !words.is_empty() {
        let t = w.spawn((Words, Text::new(words), TextFont { font_size: FontSize::Px(p.f("fontSize")), ..default() }, TextColor(p.color("color")))).id();
        w.entity_mut(t).insert(ChildOf(e));
    }
    if kind == "bar" {
        let b = w.spawn((Bar, Node { width: percent(p.f("value").clamp(0.0, 1.0) * 100.0), height: percent(100), ..default() }, BackgroundColor(p.color("color")))).id();
        w.entity_mut(b).insert(ChildOf(e));
    }
    if kind == "button" { w.entity_mut(e).insert(Button { event: p.s("event"), color: p.color("background") }); }
    let image = p.s("image");
    if !image.is_empty() { let h = w.resource::<AssetServer>().load(image); w.entity_mut(e).insert(ImageNode::new(h)); }
}

/// Нажатия считаем сами: в редакторе игра рисуется в картинку, и мышь окна к ней не относится.
fn press(mut buttons: Query<(Entity, &Button, &ComputedNode, &UiGlobalTransform, &mut BackgroundColor, &InheritedVisibility)>, input: Res<crate::input::Input>, game: Res<Game>, mode: Res<Mode>, mut mail: ResMut<crate::host::Mail>, windows: Query<&Window>) {
    let k = if game.target.is_some() { 1.0 } else { windows.iter().next().map_or(1.0, |w| w.scale_factor()) };
    let _ = mode;
    for (e, b, n, t, mut c, see) in &mut buttons {
        let over = see.get() && n.contains_point(*t, input.mouse * k);
        let color = if over { b.color.mix(&Color::WHITE, 0.18) } else { b.color };
        if c.0 != color { c.0 = color }
        if over && input.pressed.contains("MouseLeft") && !b.event.is_empty() {
            mail.0.push((None, b.event.clone(), crate::host::number(e)));
        }
    }
    let _ = Value::Null;
}
