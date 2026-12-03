use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::picking::events::PointerClick;
use bevy::picking::prelude::{Pickable, PointerButton};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::capture::PreviewImageNode;

use super::ui::DrawerRoot;
use super::visualization_packet::{CHANNEL_NAME, Packet, poll};

const POLL_INTERVAL: Duration = Duration::from_millis(33);
const STREAM_TIMEOUT: Duration = Duration::from_millis(300);
const HISTORY_NS: u64 = 5_000_000_000;
const PLOT_WIDTH: u32 = 424;
const PLOT_HEIGHT: u32 = 84;
const PLOT_COLORS: [[u8; 4]; 3] = [[98, 214, 251, 255], [245, 200, 89, 255], [236, 124, 219, 255]];
const BACKGROUND: [u8; 4] = [13, 20, 29, 255];

pub(super) struct VisualizationPlugin;

impl Plugin for VisualizationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<View>()
            .add_systems(PostStartup, setup)
            .add_observer(handle_buttons)
            .add_systems(Update, (poll_sidecar, show).chain());
    }
}

#[derive(Clone, Copy)]
struct Sample {
    time: u64,
    angles: [Option<f32>; 6],
}

#[derive(Resource)]
struct View {
    path: PathBuf,
    next_poll: Instant,
    received: Option<Instant>,
    last: Option<(u64, u64)>,
    packet: Option<Packet>,
    history: VecDeque<Sample>,
    open: bool,
    horizon: bool,
    dirty: bool,
}

impl Default for View {
    fn default() -> Self {
        let directory = std::env::var_os("TALOS_SHM_DIR").map(PathBuf::from).unwrap_or_else(|| {
            if cfg!(windows) { std::env::temp_dir().join("talos_shm") } else { PathBuf::from("/tmp") }
        });
        Self {
            path: directory.join(CHANNEL_NAME), next_poll: Instant::now(), received: None,
            last: None, packet: None, history: VecDeque::new(), open: false, horizon: false, dirty: true,
        }
    }
}

#[derive(Component, Clone, Copy)]
enum VisualButton { Toggle, Mode }
#[derive(Component)]
struct Panel;
#[derive(Component)]
enum Caption { Status, Legend, Axis(usize) }
#[derive(Resource)]
struct Textures { overlay: Handle<Image>, plots: [Handle<Image>; 2] }
#[derive(Component)]
struct MainViewOverlay;

fn button(label: &str, action: VisualButton) -> impl Bundle {
    (
        Pickable::default(), action,
        Node { padding: UiRect::axes(Val::Px(7.0), Val::Px(4.0)), ..default() },
        BackgroundColor(Color::srgb(0.11, 0.23, 0.37)),
        children![(Text::new(label), TextFont::from_font_size(12.0), TextColor(Color::WHITE), Pickable::IGNORE)],
    )
}

fn setup(
    mut commands: Commands,
    drawer: Query<Entity, With<DrawerRoot>>,
    main_preview: Query<Entity, With<PreviewImageNode>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Ok(drawer) = drawer.single() else { return; };
    let toggle = commands.spawn(button("Tracker / Planner", VisualButton::Toggle)).id();
    commands.entity(drawer).insert_children(1, &[toggle]);
    let overlay = images.add(make_texture(1, 1, vec![0; 4]));
    let plots = std::array::from_fn(|_| images.add(make_texture(1, 1, BACKGROUND.to_vec())));
    if let Ok(main_preview) = main_preview.single() {
        // Use the same rectangle and scaling as the live capture preview.
        commands.entity(main_preview).with_child((
            MainViewOverlay,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                display: Display::None,
                ..default()
            },
            ImageNode::new(overlay.clone()),
            Pickable::IGNORE,
        ));
    }
    commands.spawn((
        Panel,
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(12.0), right: Val::Px(360.0), width: Val::Px(444.0),
            max_width: Val::Vw(54.0),
            display: Display::None, flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0),
            padding: UiRect::all(Val::Px(9.0)), border: UiRect::all(Val::Px(1.0)), ..default()
        },
        BackgroundColor(Color::srgba(0.07, 0.10, 0.15, 0.94)),
        BorderColor::all(Color::srgb(0.2, 0.45, 0.6)), GlobalZIndex(52),
        children![
            (Text::new("Tracker / Planner"), TextFont::from_font_size(14.0), TextColor(Color::WHITE)),
            (Text::new("Waiting for telemetry"), Caption::Status, TextFont::from_font_size(11.0)),
            button("History / MPC", VisualButton::Mode),
            (Text::new(""), Caption::Legend, TextFont::from_font_size(11.0)),
            (Text::new(""), Caption::Axis(0), TextFont::from_font_size(11.0)),
            (ImageNode::new(plots[0].clone()), Node { width: Val::Percent(100.0), height: Val::Px(77.0), ..default() }),
            (Text::new(""), Caption::Axis(1), TextFont::from_font_size(11.0)),
            (ImageNode::new(plots[1].clone()), Node { width: Val::Percent(100.0), height: Val::Px(77.0), ..default() }),
        ],
    ));
    commands.insert_resource(Textures { overlay, plots });
}

fn poll_sidecar(mut view: ResMut<View>) {
    let now = Instant::now();
    if now < view.next_poll { return; }
    view.next_poll = now + POLL_INTERVAL;
    if let Ok(Some(packet)) = poll(&view.path, view.last) {
        if view.last.is_none_or(|(session, _)| packet.session != session) {
            view.history.clear();
        }
        view.last = Some((packet.session, packet.sequence));
        view.received = Some(now);
        view.history.retain(|sample| sample.time >= packet.plan_ns.saturating_sub(HISTORY_NS));
        let mut angles = packet.angles;
        for i in [0, 2, 4] {
            if let Some(angle) = angles[i] {
                let anchor = view.history.back().and_then(|sample| sample.angles[i]).or(angles[0]);
                angles[i] = Some(anchor.map_or(angle, |previous| unwrap(angle, previous)));
            }
        }
        view.history.push_back(Sample { time: packet.plan_ns, angles });
        view.packet = Some(packet);
        view.dirty = true;
    } else if view.packet.is_some() && view.received.is_some_and(|at| now.duration_since(at) > STREAM_TIMEOUT) {
        view.packet = None;
        view.history.clear();
        view.dirty = true;
    }
}

fn unwrap(angle: f32, previous: f32) -> f32 {
    previous + (angle - previous + 180.0).rem_euclid(360.0) - 180.0
}

fn handle_buttons(event: On<PointerClick>, buttons: Query<&VisualButton>, mut view: ResMut<View>) {
    if event.button != PointerButton::Primary { return; }
    let Ok(action) = buttons.get(event.entity) else { return; };
    match action {
        VisualButton::Toggle => view.open = !view.open,
        VisualButton::Mode => view.horizon = !view.horizon,
    }
    view.dirty = true;
}

fn show(
    mut view: ResMut<View>, textures: Option<Res<Textures>>, mut images: ResMut<Assets<Image>>,
    mut buttons: Query<(&VisualButton, &mut Node), (Without<Panel>, Without<MainViewOverlay>)>,
    mut panel: Query<&mut Node, (With<Panel>, Without<VisualButton>, Without<MainViewOverlay>)>,
    mut overlay: Query<&mut Node, (With<MainViewOverlay>, Without<VisualButton>, Without<Panel>)>,
    mut captions: Query<(&Caption, &mut Text)>,
) {
    let Some(textures) = textures else { return; };
    if !view.dirty { return; }
    view.dirty = false;
    for (button, mut node) in &mut buttons {
        if matches!(button, VisualButton::Toggle) {
            node.display = if view.last.is_some() { Display::Flex } else { Display::None };
        }
    }
    if let Ok(mut node) = panel.single_mut() {
        node.display = if view.open { Display::Flex } else { Display::None };
    }
    if let Ok(mut node) = overlay.single_mut() {
        let packet = view.packet.as_ref().filter(|packet| view.open && !packet.overlays.is_empty());
        node.display = if let Some(packet) = packet {
            if let Some(mut image) = images.get_mut(&textures.overlay) {
                *image = draw_overlay(packet);
            }
            Display::Flex
        } else {
            Display::None
        };
    }
    if !view.open { return; }
    let (status, legend, labels) = if let Some(packet) = &view.packet {
        let labels: [String; 2] = std::array::from_fn(|axis| {
            let (texture, bounds) = draw_plot(&view, axis);
            if let Some(mut image) = images.get_mut(&textures.plots[axis]) { *image = texture; }
            let name = if axis == 0 { "Yaw" } else { "Pitch" };
            bounds.map_or_else(|| format!("{name} (deg)"), |(a, b)| format!("{name} (deg)    {a:.2} to {b:.2}"))
        });
        let branch = ["Pending", "Tracker", "Compensated", "Fallback"][packet.branch as usize];
        let state = ["Unknown", "Lost", "Detecting", "Tracking", "Temp lost"][packet.tracker_state as usize];
        let age = packet.plan_ns.saturating_sub(packet.capture_ns) as f64 / 1e6;
        let status = format!("Frame {}  |  {:.0} ms  |  {} detections\n{} / {}  |  Control {}  |  Fire advice {}\nBlue detection   Green tracker   Pink aim",
            packet.frame, age, packet.detection_count, branch, state,
            if packet.control { "on" } else { "off" }, if packet.fire { "on" } else { "off" });
        let legend = if view.horizon { "MPC 0-0.49 s   Yellow reference   Pink output" }
            else { "History 5 s   Blue feedback   Yellow reference   Pink output" };
        (status, legend, labels)
    } else {
        for handle in &textures.plots {
            if let Some(mut image) = images.get_mut(handle) { *image = make_texture(1, 1, BACKGROUND.to_vec()); }
        }
        ("Telemetry disconnected".to_string(), "", ["Yaw (deg)".to_string(), "Pitch (deg)".to_string()])
    };
    for (caption, mut text) in &mut captions {
        text.0 = match caption {
            Caption::Status => status.clone(), Caption::Legend => legend.to_string(), Caption::Axis(i) => labels[*i].clone(),
        };
    }
}

fn make_texture(width: u32, height: u32, pixels: Vec<u8>) -> Image {
    Image::new(Extent3d { width, height, depth_or_array_layers: 1 }, TextureDimension::D2, pixels,
               TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default())
}

struct Canvas { width: u32, height: u32, pixels: Vec<u8> }

impl Canvas {
    fn plot(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height { return; }
        let i = ((y as u32 * self.width + x as u32) * 4) as usize;
        self.pixels[i..i + 4].copy_from_slice(&color);
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2], color: [u8; 4]) {
        let count = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil() as u32;
        for i in 0..=count {
            let t = i as f32 / count.max(1) as f32;
            self.plot((a[0] + (b[0] - a[0]) * t).round() as i32,
                      (a[1] + (b[1] - a[1]) * t).round() as i32, color);
        }
    }

    fn image(self) -> Image { make_texture(self.width, self.height, self.pixels) }
}

fn draw_overlay(packet: &Packet) -> Image {
    let mut canvas = Canvas {
        width: packet.width,
        height: packet.height,
        pixels: vec![0; (packet.width * packet.height * 4) as usize],
    };
    for overlay in &packet.overlays {
        let color = match overlay.kind {
            1 => [80, 208, 255, 255], 2 => [116, 240, 147, 255],
            _ => [242, 123, 232, 255],
        };
        let points = overlay.points.map(|p| [p[0] * packet.width as f32, p[1] * packet.height as f32]);
        if overlay.kind == 3 {
            let [x, y] = points.iter().fold([0.0, 0.0], |sum, p| [sum[0] + p[0]/4.0, sum[1] + p[1]/4.0]);
            canvas.line([x - 7.0, y], [x + 7.0, y], color);
            canvas.line([x, y - 7.0], [x, y + 7.0], color);
        } else {
            for i in 0..4 { canvas.line(points[i], points[(i + 1) % 4], color); }
        }
    }
    canvas.image()
}

fn draw_plot(view: &View, axis: usize) -> (Image, Option<(f32, f32)>) {
    let mut canvas = Canvas { width: PLOT_WIDTH, height: PLOT_HEIGHT,
                              pixels: BACKGROUND.repeat((PLOT_WIDTH * PLOT_HEIGHT) as usize) };
    let mut samples = Vec::new();
    if view.horizon {
        if let Some(packet) = &view.packet {
            let mut previous: [Option<f32>; 3] = [None; 3];
            for (i, item) in packet.horizon.iter().enumerate() {
                let mut values = [None, Some(item[axis].to_degrees()), Some(item[2+axis].to_degrees())];
                for j in 1..3 {
                    values[j] = values[j].filter(|v| v.is_finite()).map(|v| {
                        if axis == 0 { previous[j].or(values[1]).map_or(v, |last| unwrap(v, last)) } else { v }
                    });
                }
                previous = values;
                samples.push((i as f32 / 49.0, values));
            }
        }
    } else if let Some(last) = view.history.back() {
        let origin = last.time.saturating_sub(HISTORY_NS);
        samples.extend(view.history.iter().map(|s| (
            s.time.saturating_sub(origin) as f32 / HISTORY_NS as f32,
            [s.angles[axis], s.angles[2+axis], s.angles[4+axis]],
        )));
    }
    let (min, max) = samples.iter().flat_map(|(_, sample)| sample.iter().flatten()).fold(
        (f32::INFINITY, f32::NEG_INFINITY), |(min, max), &v| (min.min(v), max.max(v)),
    );
    if !min.is_finite() { return (canvas.image(), None); }
    let margin = ((max - min) * 0.09).max(0.4);
    let (min, max) = (min - margin, max + margin);
    for i in 0..=5 {
        let x = i as f32 * (PLOT_WIDTH - 1) as f32 / 5.0;
        canvas.line([x, 0.0], [x, (PLOT_HEIGHT - 1) as f32], [37, 52, 66, 255]);
    }
    let point = |x: f32, y: f32| [x * (PLOT_WIDTH - 1) as f32, (max - y) / (max - min) * (PLOT_HEIGHT - 1) as f32];
    for pair in samples.windows(2) {
        let [(x0, a), (x1, b)] = pair else { continue; };
        if !view.horizon && x1 - x0 > 0.04 { continue; }
        for (i, color) in PLOT_COLORS.iter().enumerate() {
            if let (Some(a), Some(b)) = (a[i], b[i]) { canvas.line(point(*x0, a), point(*x1, b), *color); }
        }
    }
    (canvas.image(), Some((min, max)))
}
