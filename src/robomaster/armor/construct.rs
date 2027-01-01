use crate::config::{ArmorStyle, SimulationConfig};
use crate::query;
use crate::robomaster::armor::rm2027::{
    Rm2027ArmorAssets, build_rm2027_strike_collider, compute_armor_face_transform,
};
use crate::robomaster::prelude::{ArmorLabel, ArmorSpec, MarkerData, Team, extract_markers};
use crate::setup::ScanOutpost;
use crate::testing::kinematics::{MapSelection, TargetKinematicsConfig};
use crate::util::entity_query::HierarchyQuery;
use avian3d::prelude::{
    Collider, ColliderConstructor, ColliderConstructorHierarchy, ColliderDisabled, CollisionLayers,
    TrimeshFlags,
};
use bevy::app::App;
use bevy::ecs::system::SystemParam;
use bevy::ecs::system::lifetimeless::Read;
use bevy::math::Affine3A;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::pbr::{MeshMaterial3d, StandardMaterial};
use bevy::prelude::{
    Added, Assets, Changed, ChildOf, Children, Commands, Component, Entity, Image,
    IntoScheduleConfigs, Local, Mesh, Mesh3d, Name, Plugin, Quat, Query, Res, ResMut, Transform,
    Update, Vec3, Visibility, With, info, warn,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Component, Debug)]
pub struct ScanArmor {
    pub team: Team,
    pub spec: ArmorSpec,
}

impl ScanArmor {
    pub const fn new(team: Team, spec: ArmorSpec) -> Self {
        Self { team, spec }
    }
}

#[derive(Component, Clone, Debug)]
pub struct VertexData {
    pub side: Side,
    pub points: Vec<Vec3>,
}

#[derive(Component, Clone, Debug)]
pub struct LightStrip {
    pub side: Side,
    pub visibility_id: u32,
    pub mask_triangles: Vec<Vec3>,
}

#[derive(Component, Clone, Debug)]
pub struct Armor {
    pub name: String,
    pub team: Team,
    pub spec: ArmorSpec,
    pub label: ArmorLabel,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct ArmorSticker {
    pub root: Entity,
    pub label: ArmorLabel,
}

#[derive(Component, Clone, Debug)]
pub struct ArmorStickerSelection {
    pub label: ArmorLabel,
    pub sequence_index: usize,
}

impl ArmorStickerSelection {
    pub fn new(label: ArmorLabel) -> Self {
        Self {
            label,
            sequence_index: ArmorLabel::index_from_small(label),
        }
    }

    pub fn advance_debug_sequence(&mut self) -> ArmorLabel {
        let sequence = ArmorLabel::sequence_small();
        self.sequence_index += 1;
        self.sequence_index %= sequence.len();
        self.label = sequence[self.sequence_index];
        self.label
    }
}

/// Tracks both legacy GLB and procedural RM2027 visual/collider subtrees for one `ARMOR_ROOT`,
/// enabling startup selection and live hot-reload switching via `config.toml`.
#[derive(Component, Clone, Debug)]
pub struct ArmorStyleBinding {
    pub legacy_visuals: Vec<Entity>,
    pub legacy_collider_root: Entity,
    pub rm2027_root: Entity,
    pub rm2027_screen: Entity,
    pub rm2027_collider: Entity,
    pub team: Team,
    pub legacy_spec: ArmorSpec,
    pub applied_style: Option<ArmorStyle>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }
}

#[derive(SystemParam)]
pub struct ArmorConstructor<'w, 's> {
    commands: Commands<'w, 's>,
    children: Query<'w, 's, Read<Children>>,
    child_of: Query<'w, 's, Read<ChildOf>>,
    name: Query<'w, 's, Read<Name>, With<ChildOf>>,
    transforms: Query<'w, 's, Read<Transform>>,
    mesh_query: Query<'w, 's, Read<Mesh3d>>,
    collision_layers: Query<'w, 's, Read<CollisionLayers>>,
    mesh_assets: ResMut<'w, Assets<Mesh>>,
    image_assets: ResMut<'w, Assets<Image>>,
    material_assets: ResMut<'w, Assets<StandardMaterial>>,
    rm2027_assets: ResMut<'w, Rm2027ArmorAssets>,
    sim_config: Option<Res<'w, SimulationConfig>>,
}

#[derive(Component, Clone)]
pub struct ArmorRoot {
    pub id: ArmorId,
}

impl ArmorRoot {
    pub fn light_visibility_id(&self, side: Side) -> u32 {
        u32::try_from(self.id.as_usize() * 2 + side.index() + 1)
            .expect("Armor light visibility ID exceeds u32")
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct ArmorId(usize);

impl ArmorId {
    pub const fn as_usize(self) -> usize {
        self.0
    }
}

#[derive(Component, Clone)]
pub struct ArmorParts {
    marker: Entity,
    lights: [Vec<Entity>; 2],
    vertices: [Entity; 2],
}

macro_rules! impl_side {
    ($method_name:ident, $field:ident) => {
        #[inline]
        #[must_use]
        pub fn $method_name(&self, side: Side) -> Entity {
            self.$field[side.index()]
        }
    };
}

impl ArmorParts {
    impl_side!(vertex, vertices);

    #[inline]
    #[must_use]
    pub fn lights(&self, side: Side) -> &[Entity] {
        self.lights[side.index()].as_slice()
    }

    #[inline]
    #[must_use]
    pub fn marker(&self) -> Entity {
        self.marker
    }
}

impl ArmorConstructor<'_, '_> {
    fn get_mesh(&self, entity: Entity) -> Option<&Mesh> {
        let mesh_handle = self.mesh_query.get(entity).ok()?;
        self.mesh_assets.get(mesh_handle)
    }

    fn relative_affine(&self, entity: Entity, ancestor: Entity) -> Affine3A {
        let mut cur = entity;
        let mut acc = Affine3A::IDENTITY;
        while cur != ancestor {
            if let Ok(tf) = self.transforms.get(cur) {
                acc = tf.compute_affine() * acc;
            }
            let Ok(parent) = self.child_of.get(cur) else {
                break;
            };
            cur = parent.parent();
        }
        acc
    }

    fn world_rotation(&self, entity: Entity) -> Quat {
        let mut cur = entity;
        let mut rot = Quat::IDENTITY;
        loop {
            if let Ok(tf) = self.transforms.get(cur) {
                rot = tf.rotation * rot;
            }
            let Ok(parent) = self.child_of.get(cur) else {
                break;
            };
            cur = parent.parent();
        }
        rot
    }

    fn collect_mesh_points_in_root(&self, subtree_root: Entity, armor_root: Entity) -> Vec<Vec3> {
        let mut points = Vec::new();
        let mut append_entity = |entity: Entity| {
            let Some(mesh) = self.get_mesh(entity) else {
                return;
            };
            let Some(local_pts) = extract_vertices(mesh) else {
                return;
            };
            let affine = self.relative_affine(entity, armor_root);
            points.extend(local_pts.into_iter().map(|p| affine.transform_point3(p)));
        };
        append_entity(subtree_root);
        for desc in self.children.iter_descendants(subtree_root) {
            append_entity(desc);
        }
        points
    }

    fn process_marker(
        &mut self,
        entity: Entity,
        name: &str,
        armor_data: &ScanArmor,
    ) -> Option<MarkerData> {
        let mesh = self.get_mesh(entity)?;
        let vertices = extract_markers(mesh)?;

        info!(
            "Armor {:?}_{:?}_{:?}@'{}': Added marker with {} points",
            armor_data.team,
            armor_data.spec.armor_type(),
            armor_data.spec.label(),
            name,
            vertices.len()
        );

        self.commands
            .entity(entity)
            .insert((MarkerData(vertices), Visibility::Hidden));
        Some(MarkerData(vertices))
    }

    fn extract_vertex(
        &mut self,
        entity: Entity,
        name: &str,
        armor_data: &ScanArmor,
    ) -> Option<Vec<Vec3>> {
        let mesh = self.get_mesh(entity)?;

        let vertices = extract_vertices(mesh)?;

        info!(
            "Armor {:?}_{:?}_{:?}@'{}': Extracted {} vertices",
            armor_data.team,
            armor_data.spec.armor_type(),
            armor_data.spec.label(),
            name,
            vertices.len()
        );

        Some(vertices)
    }

    fn process_armor_root(
        &mut self,
        root: Entity,
        armor_name: String,
        armor_data: &ScanArmor,
    ) -> Option<ArmorRoot> {
        let active_style = self
            .sim_config
            .as_deref()
            .map(|cfg| cfg.armor.style)
            .unwrap_or_default();
        let active_spec = match active_style {
            ArmorStyle::Legacy => armor_data.spec,
            ArmorStyle::Rm2027 => armor_data.spec.as_small(),
        };

        let query = HierarchyQuery::new(self.child_of, self.children, self.name);
        let root_query = query.of(root).flatten();

        let armor_entity = query!(root_query, .."ARMOR")?;
        let base_entity = query!(root_query, .."BASE");
        let center_entity = query!(root_query, .."CENTER");
        let c_root = query!(root_query, .."_C");

        let collision_layers = self
            .collision_layers
            .get(armor_entity)
            .copied()
            .unwrap_or_default();
        self.commands.entity(armor_entity).insert(
            ColliderConstructorHierarchy::new(ColliderConstructor::TrimeshFromMeshWithConfig(
                TrimeshFlags::MERGE_DUPLICATE_VERTICES,
            ))
            .with_default_layers(collision_layers),
        );

        {
            let children = self.children;
            let name = self.name;
            children
                .iter_descendants(root)
                .filter_map(|v| name.get(v).ok().map(|name| (name, v)))
                .for_each(|(elem_name, armor_elem)| {
                    self.commands.entity(armor_elem).insert(Armor {
                        name: elem_name.to_string(),
                        team: armor_data.team,
                        spec: active_spec,
                        label: armor_data.spec.label(),
                    });
                });
        }

        let light_roots = [
            [query!(root_query, .."L_L")?, query!(root_query, .."L_R")?],
            [
                query!(root_query, .."L_L_RED")?,
                query!(root_query, .."L_R_RED")?,
            ],
        ];
        let (light_roots, hide) = match armor_data.team {
            Team::Red => (light_roots[1], light_roots[0]),
            Team::Blue => (light_roots[0], light_roots[1]),
        };
        for hide in hide {
            self.commands.entity(hide).despawn();
        }

        static ID: AtomicUsize = AtomicUsize::new(0);
        let ar = ArmorRoot {
            id: ArmorId(ID.fetch_add(1, Ordering::SeqCst)),
        };

        let lights = light_roots.map(|light_root| {
            self.children
                .iter_descendants(light_root)
                .filter(|entity| self.mesh_query.contains(*entity))
                .collect::<Vec<_>>()
        });
        if lights.iter().any(Vec::is_empty) {
            return None;
        }
        for (light_meshes, side) in [(&lights[0], Side::Left), (&lights[1], Side::Right)] {
            for &light in light_meshes {
                let mask_triangles = self.get_mesh(light).and_then(extract_triangle_vertices)?;
                self.commands.entity(light).insert(LightStrip {
                    side,
                    visibility_id: ar.light_visibility_id(side),
                    mask_triangles,
                });
            }
        }

        let marker = query!(root_query, .."MARKER", ...)?;
        self.process_marker(marker, &armor_name, armor_data)?;

        let vertex = [
            (Side::Left, query!(root_query, .."VERTEX_L", ...)?),
            (Side::Right, query!(root_query, .."VERTEX_R", ...)?),
        ];
        let vertices = vertex.map(|(side, vertex)| {
            let v = self
                .extract_vertex(vertex, &armor_name, armor_data)
                .unwrap();
            self.commands.entity(vertex).insert((
                VertexData {
                    side,
                    points: v.clone(),
                },
                Visibility::Hidden,
            ));
            vertex
        });
        {
            let c_query = query!(root_query, .."_C", ref).flatten();
            c_query.clone().any().into_iter().for_each(|e| {
                self.commands.entity(e).insert(Visibility::Hidden);
            });
            for slot in armor_data.spec.sticker_slots() {
                let sticker = c_query.clone().suffix(slot.name_suffix).one()?;
                self.commands.entity(sticker).insert((
                    ArmorSticker {
                        root,
                        label: slot.label,
                    },
                    match slot.label == armor_data.spec.label() {
                        true => Visibility::Inherited,
                        false => Visibility::Hidden,
                    },
                ));
            }
        }

        // Compute canonical RM2027 plate pose on this ARMOR_ROOT and spawn its procedural
        // housing, dot-matrix LED screen, and [1] effective strike collider alongside the legacy
        // meshes so config.toml can switch cleanly at startup or via hot-reload.
        let marker_pts_in_root = self.collect_mesh_points_in_root(marker, root);
        let armor_pts_in_root = self.collect_mesh_points_in_root(armor_entity, root);
        let base_pts_in_root = base_entity
            .map(|e| self.collect_mesh_points_in_root(e, root))
            .filter(|pts| !pts.is_empty());
        let world_up_in_root = self.world_rotation(root).inverse() * Vec3::Y;

        if let Some(face_transform) = compute_armor_face_transform(
            &marker_pts_in_root,
            &armor_pts_in_root,
            base_pts_in_root.as_deref(),
            world_up_in_root,
        ) {
            let housing_mesh = self.rm2027_assets.housing_mesh(&mut self.mesh_assets);
            let housing_material = self
                .rm2027_assets
                .housing_material(&mut self.material_assets);
            let screen_mesh = self.rm2027_assets.screen_mesh(&mut self.mesh_assets);
            let screen_material = self.rm2027_assets.screen_material(
                armor_data.team,
                armor_data.spec.label(),
                &mut self.image_assets,
                &mut self.material_assets,
            );

            let rm2027_vis = match active_style {
                ArmorStyle::Legacy => Visibility::Hidden,
                ArmorStyle::Rm2027 => Visibility::Inherited,
            };

            let rm2027_root = self
                .commands
                .spawn((
                    Name::new(format!("{armor_name}_RM2027")),
                    face_transform,
                    rm2027_vis,
                    Armor {
                        name: format!("{armor_name}_RM2027"),
                        team: armor_data.team,
                        spec: active_spec,
                        label: armor_data.spec.label(),
                    },
                ))
                .id();

            let rm2027_housing = self
                .commands
                .spawn((
                    Name::new("RM2027_HOUSING"),
                    Mesh3d(housing_mesh),
                    MeshMaterial3d(housing_material),
                    Transform::IDENTITY,
                ))
                .id();

            let rm2027_screen = self
                .commands
                .spawn((
                    Name::new("RM2027_SCREEN"),
                    Mesh3d(screen_mesh),
                    MeshMaterial3d(screen_material),
                    Transform::IDENTITY,
                ))
                .id();

            let mut collider_cmd = self.commands.spawn((
                Name::new("RM2027_STRIKE_COLLIDER"),
                build_rm2027_strike_collider(),
                collision_layers,
                Transform::IDENTITY,
            ));
            if active_style != ArmorStyle::Rm2027 {
                collider_cmd.insert(ColliderDisabled);
            }
            let rm2027_collider = collider_cmd.id();

            self.commands
                .entity(rm2027_root)
                .add_children(&[rm2027_housing, rm2027_screen, rm2027_collider]);
            self.commands.entity(root).add_child(rm2027_root);

            let mut legacy_visuals = vec![armor_entity, light_roots[0], light_roots[1]];
            if let Some(base) = base_entity {
                legacy_visuals.push(base);
            }
            if let Some(center) = center_entity {
                legacy_visuals.push(center);
            }
            if let Some(c_entity) = c_root {
                legacy_visuals.push(c_entity);
            }

            if active_style == ArmorStyle::Rm2027 {
                for &entity in &legacy_visuals {
                    self.commands.entity(entity).insert(Visibility::Hidden);
                }
            }

            self.commands.entity(root).insert(ArmorStyleBinding {
                legacy_visuals,
                legacy_collider_root: armor_entity,
                rm2027_root,
                rm2027_screen,
                rm2027_collider,
                team: armor_data.team,
                legacy_spec: armor_data.spec,
                applied_style: None,
            });
        } else {
            warn!(
                "Armor '{}' could not derive RM2027 face frame; keeping legacy armor only",
                armor_name
            );
        }

        self.commands.entity(root).insert(Armor {
            name: armor_name.clone(),
            team: armor_data.team,
            spec: active_spec,
            label: armor_data.spec.label(),
        });

        let parts = ArmorParts {
            marker,
            lights,
            vertices,
        };
        self.commands.entity(root).insert((
            ar.clone(),
            parts,
            ArmorStickerSelection::new(armor_data.spec.label()),
        ));
        Some(ar)
    }
}

/// 从Mesh中提取所有顶点
pub fn extract_vertices(mesh: &Mesh) -> Option<Vec<Vec3>> {
    mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        .and_then(|values| {
            if let VertexAttributeValues::Float32x3(vec) = values {
                Some(vec.iter().map(|&p| Vec3::from(p)).collect())
            } else {
                None
            }
        })
        .filter(|points: &Vec<Vec3>| !points.is_empty())
}

fn extract_triangle_vertices(mesh: &Mesh) -> Option<Vec<Vec3>> {
    if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
        return None;
    }
    let positions = extract_vertices(mesh)?;
    let mut triangles = Vec::new();
    let mut append = |index: usize| {
        if let Some(position) = positions.get(index) {
            triangles.push(*position);
        }
    };

    match mesh.indices() {
        Some(Indices::U16(indices)) => {
            for &index in indices {
                append(index as usize);
            }
        }
        Some(Indices::U32(indices)) => {
            for &index in indices {
                append(index as usize);
            }
        }
        None => {
            for index in 0..positions.len() {
                append(index);
            }
        }
    }

    let trailing = triangles.len() % 3;
    if trailing != 0 {
        triangles.truncate(triangles.len() - trailing);
    }
    (!triangles.is_empty()).then_some(triangles)
}

fn insert(
    root: Query<(Entity, Read<ScanArmor>), Added<ScanArmor>>,
    mut constructor: ArmorConstructor,
) {
    for (root_entity, armor_data) in root.iter() {
        let children = constructor.children;
        let name = constructor.name;
        children
            .iter_descendants(root_entity)
            .filter_map(|child| {
                name.get(child)
                    .ok()
                    .filter(|name| name.contains("ARMOR_ROOT"))
                    .map(|name| (child, name))
            })
            .for_each(|(ent, name)| {
                constructor.process_armor_root(ent, name.to_string(), armor_data);
            })
    }
}

fn set_collider_enabled(commands: &mut Commands, entity: Entity, enabled: bool) {
    if enabled {
        commands.entity(entity).remove::<ColliderDisabled>();
    } else {
        commands.entity(entity).insert(ColliderDisabled);
    }
}

fn sync_armor_style(
    mut commands: Commands,
    sim_config: Option<Res<SimulationConfig>>,
    kinematics: Option<Res<TargetKinematicsConfig>>,
    mut last_style: Local<Option<ArmorStyle>>,
    mut last_map: Local<Option<MapSelection>>,
    added_colliders: Query<Entity, Added<Collider>>,
    mut bindings: Query<(Entity, &mut ArmorStyleBinding)>,
    children: Query<&Children>,
    child_of: Query<&ChildOf>,
    colliders: Query<(), With<Collider>>,
    scan_outposts: Query<(), With<ScanOutpost>>,
    mut armors: Query<&mut Armor>,
) {
    let target_style = sim_config
        .as_deref()
        .map(|cfg| cfg.armor.style)
        .unwrap_or_default();
    let current_map = kinematics
        .as_deref()
        .map(|k| k.selected_map)
        .unwrap_or(MapSelection::MatchArena);

    let style_changed = *last_style != Some(target_style);
    let map_changed = *last_map != Some(current_map);
    let has_pending_binding = bindings
        .iter()
        .any(|(_, b)| b.applied_style != Some(target_style));

    if !style_changed && !map_changed && !has_pending_binding && added_colliders.is_empty() {
        return;
    }

    if style_changed {
        if let Some(prev) = *last_style {
            info!("Armor style switched: {:?} -> {:?}", prev, target_style);
        }
        *last_style = Some(target_style);
    }
    *last_map = Some(current_map);

    let flat_arena_active = current_map == MapSelection::FlatArena;

    for (root, mut binding) in &mut bindings {
        let style_switched = binding.applied_style != Some(target_style);
        let outpost_hidden_in_flat = flat_arena_active
            && child_of
                .iter_ancestors(root)
                .any(|anc| scan_outposts.contains(anc));

        if style_switched {
            let (legacy_vis, rm2027_vis) = match target_style {
                ArmorStyle::Legacy => (Visibility::Inherited, Visibility::Hidden),
                ArmorStyle::Rm2027 => (Visibility::Hidden, Visibility::Inherited),
            };
            for &entity in &binding.legacy_visuals {
                commands.entity(entity).insert(legacy_vis);
            }
            commands.entity(binding.rm2027_root).insert(rm2027_vis);

            let active_spec = match target_style {
                ArmorStyle::Legacy => binding.legacy_spec,
                ArmorStyle::Rm2027 => binding.legacy_spec.as_small(),
            };
            if let Ok(mut armor) = armors.get_mut(root) {
                armor.spec = active_spec;
            }
            for desc in children.iter_descendants(root) {
                if let Ok(mut armor) = armors.get_mut(desc) {
                    armor.spec = active_spec;
                }
            }
            binding.applied_style = Some(target_style);
        }

        let enable_legacy_collider = !outpost_hidden_in_flat && target_style == ArmorStyle::Legacy;
        let enable_rm2027_collider = !outpost_hidden_in_flat && target_style == ArmorStyle::Rm2027;

        if colliders.contains(binding.legacy_collider_root) {
            set_collider_enabled(&mut commands, binding.legacy_collider_root, enable_legacy_collider);
        }
        for desc in children.iter_descendants(binding.legacy_collider_root) {
            if colliders.contains(desc) {
                set_collider_enabled(&mut commands, desc, enable_legacy_collider);
            }
        }
        set_collider_enabled(&mut commands, binding.rm2027_collider, enable_rm2027_collider);
    }
}

fn sync_armor_stickers(
    mut commands: Commands,
    selections: Query<
        (Entity, &ArmorStickerSelection, Option<&ArmorStyleBinding>),
        Changed<ArmorStickerSelection>,
    >,
    stickers: Query<(Entity, &ArmorSticker)>,
    mut rm2027_assets: ResMut<Rm2027ArmorAssets>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut mesh_materials: Query<&mut MeshMaterial3d<StandardMaterial>>,
) {
    for (root, selection, binding) in &selections {
        for (entity, sticker) in &stickers {
            if sticker.root != root {
                continue;
            }
            commands
                .entity(entity)
                .insert(match sticker.label == selection.label {
                    true => Visibility::Inherited,
                    false => Visibility::Hidden,
                });
        }
        if let Some(binding) = binding {
            let next_mat = rm2027_assets.screen_material(
                binding.team,
                selection.label,
                &mut images,
                &mut materials,
            );
            if let Ok(mut mesh_mat) = mesh_materials.get_mut(binding.rm2027_screen) {
                mesh_mat.0 = next_mat;
            }
        }
    }
}

#[derive(Default)]
pub(super) struct ArmorConstructorPlugin;

impl Plugin for ArmorConstructorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Rm2027ArmorAssets>().add_systems(
            Update,
            (insert, sync_armor_style, sync_armor_stickers).chain(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::robomaster::prelude::{ArmorType, LargeArmorLabel};
    use bevy::asset::RenderAssetUsages;

    fn quad_mesh(points: [[f32; 3]; 4]) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, points.to_vec());
        mesh.insert_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
        mesh
    }

    fn spawn_hero_armor_fixture(app: &mut App) -> Entity {
        let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
        let marker_mesh = meshes.add(quad_mesh([
            [-0.1144, 0.0027, -0.027],
            [0.1144, 0.0027, -0.027],
            [0.1144, 0.0027, 0.027],
            [-0.1144, 0.0027, 0.027],
        ]));
        let armor_mesh = meshes.add(quad_mesh([
            [-0.115, 0.0, -0.063],
            [0.115, 0.0, -0.063],
            [0.115, 0.0, 0.063],
            [-0.115, 0.0, 0.063],
        ]));
        let base_mesh = meshes.add(quad_mesh([
            [-0.118, 0.015, -0.065],
            [0.118, 0.015, -0.065],
            [0.118, 0.015, 0.065],
            [-0.118, 0.015, 0.065],
        ]));
        let light_mesh = meshes.add(quad_mesh([
            [-0.116, 0.003, -0.029],
            [-0.104, 0.003, -0.029],
            [-0.104, 0.003, 0.029],
            [-0.116, 0.003, 0.029],
        ]));

        let world = app.world_mut();
        let vehicle_base = world
            .spawn((
                Name::new("BASE"),
                Transform::IDENTITY,
                ScanArmor::new(Team::Blue, ArmorSpec::Large(LargeArmorLabel::One)),
            ))
            .id();
        let armor_root = world
            .spawn((Name::new("1_AM12_ARMOR_ROOT"), Transform::IDENTITY))
            .id();
        let armor = world
            .spawn((
                Name::new("1__L_ARMOR"),
                Transform::IDENTITY,
                Mesh3d(armor_mesh),
                Collider::cuboid(0.23, 0.008, 0.127),
            ))
            .id();
        let base = world
            .spawn((
                Name::new("1__L_ARMOR_BASE"),
                Transform::IDENTITY,
                Mesh3d(base_mesh),
            ))
            .id();
        let center = world
            .spawn((Name::new("1__L_ARMOR_CENTER"), Transform::IDENTITY))
            .id();
        let c_root = world
            .spawn((Name::new("1__L_ARMOR_C"), Transform::IDENTITY))
            .id();
        let stickers = ["1_B_1", "1_B_3", "1_B_4", "1_B_5", "1_B_B"].map(|name| {
            world
                .spawn((Name::new(name), Transform::IDENTITY))
                .id()
        });
        world.entity_mut(c_root).add_children(&stickers);

        let ll = world
            .spawn((Name::new("1__L_ARMOR_L_L"), Transform::IDENTITY))
            .id();
        let ll_mesh = world.spawn((Transform::IDENTITY, Mesh3d(light_mesh.clone()))).id();
        world.entity_mut(ll).add_child(ll_mesh);

        let lr = world
            .spawn((Name::new("1__L_ARMOR_L_R"), Transform::IDENTITY))
            .id();
        let lr_mesh = world.spawn((Transform::IDENTITY, Mesh3d(light_mesh.clone()))).id();
        world.entity_mut(lr).add_child(lr_mesh);

        let ll_red = world
            .spawn((Name::new("1__L_ARMOR_L_L_RED"), Transform::IDENTITY))
            .id();
        let lr_red = world
            .spawn((Name::new("1__L_ARMOR_L_R_RED"), Transform::IDENTITY))
            .id();

        let marker_node = world
            .spawn((Name::new("1__L_ARMOR_MARKER"), Transform::IDENTITY))
            .id();
        let marker_leaf = world
            .spawn((Transform::IDENTITY, Mesh3d(marker_mesh)))
            .id();
        world.entity_mut(marker_node).add_child(marker_leaf);

        let vl_node = world
            .spawn((Name::new("1__L_ARMOR_VERTEX_L"), Transform::IDENTITY))
            .id();
        let vl_leaf = world
            .spawn((Transform::IDENTITY, Mesh3d(light_mesh.clone())))
            .id();
        world.entity_mut(vl_node).add_child(vl_leaf);

        let vr_node = world
            .spawn((Name::new("1__L_ARMOR_VERTEX_R"), Transform::IDENTITY))
            .id();
        let vr_leaf = world.spawn((Transform::IDENTITY, Mesh3d(light_mesh))).id();
        world.entity_mut(vr_node).add_child(vr_leaf);

        world.entity_mut(armor_root).add_children(&[
            armor,
            base,
            center,
            c_root,
            ll,
            lr,
            ll_red,
            lr_red,
            marker_node,
            vl_node,
            vr_node,
        ]);
        world.entity_mut(vehicle_base).add_child(armor_root);
        armor_root
    }

    #[test]
    fn armor_style_hot_reload_switches_visuals_colliders_spec_and_stickers() {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<StandardMaterial>>()
            .insert_resource(SimulationConfig::default())
            .add_plugins(ArmorConstructorPlugin);
        app.world_mut()
            .resource_mut::<SimulationConfig>()
            .armor
            .style = ArmorStyle::Legacy;

        let armor_root = spawn_hero_armor_fixture(&mut app);
        app.update();
        app.update();

        let binding = app
            .world()
            .get::<ArmorStyleBinding>(armor_root)
            .expect("ArmorStyleBinding should be inserted")
            .clone();
        assert_eq!(binding.applied_style, Some(ArmorStyle::Legacy));
        assert_eq!(
            *app.world().get::<Visibility>(binding.rm2027_root).unwrap(),
            Visibility::Hidden
        );
        assert!(
            app.world()
                .get::<ColliderDisabled>(binding.rm2027_collider)
                .is_some()
        );
        assert!(
            app.world()
                .get::<ColliderDisabled>(binding.legacy_collider_root)
                .is_none()
        );
        assert_eq!(
            app.world()
                .get::<Armor>(armor_root)
                .unwrap()
                .spec
                .armor_type(),
            ArmorType::Large
        );

        // Hot-reload to RM2027 style.
        app.world_mut()
            .resource_mut::<SimulationConfig>()
            .armor
            .style = ArmorStyle::Rm2027;
        app.update();

        let binding = app.world().get::<ArmorStyleBinding>(armor_root).unwrap().clone();
        assert_eq!(binding.applied_style, Some(ArmorStyle::Rm2027));
        assert_eq!(
            *app.world().get::<Visibility>(binding.rm2027_root).unwrap(),
            Visibility::Inherited
        );
        for &legacy in &binding.legacy_visuals {
            assert_eq!(
                *app.world().get::<Visibility>(legacy).unwrap(),
                Visibility::Hidden
            );
        }
        assert!(
            app.world()
                .get::<ColliderDisabled>(binding.rm2027_collider)
                .is_none()
        );
        assert!(
            app.world()
                .get::<ColliderDisabled>(binding.legacy_collider_root)
                .is_some()
        );
        assert_eq!(
            app.world()
                .get::<Armor>(armor_root)
                .unwrap()
                .spec
                .armor_type(),
            ArmorType::Small
        );

        // Debug sticker cycling (Shift+C) updates the RM2027 LED screen material.
        let before_mat = app
            .world()
            .get::<MeshMaterial3d<StandardMaterial>>(binding.rm2027_screen)
            .unwrap()
            .0
            .clone();
        app.world_mut()
            .get_mut::<ArmorStickerSelection>(armor_root)
            .unwrap()
            .advance_debug_sequence();
        app.update();
        let after_mat = app
            .world()
            .get::<MeshMaterial3d<StandardMaterial>>(binding.rm2027_screen)
            .unwrap()
            .0
            .clone();
        assert_ne!(before_mat, after_mat);

        // Hot-reload back to Legacy restores large armor spec, visuals, and collider.
        app.world_mut()
            .resource_mut::<SimulationConfig>()
            .armor
            .style = ArmorStyle::Legacy;
        app.update();
        assert_eq!(
            *app.world().get::<Visibility>(binding.rm2027_root).unwrap(),
            Visibility::Hidden
        );
        assert!(
            app.world()
                .get::<ColliderDisabled>(binding.rm2027_collider)
                .is_some()
        );
        assert!(
            app.world()
                .get::<ColliderDisabled>(binding.legacy_collider_root)
                .is_none()
        );
        assert_eq!(
            app.world()
                .get::<Armor>(armor_root)
                .unwrap()
                .spec
                .armor_type(),
            ArmorType::Large
        );
    }
}
