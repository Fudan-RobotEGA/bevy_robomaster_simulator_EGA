use avian3d::prelude::*;
use bevy::prelude::*;

use crate::components::{DartProjectile, GameLayer, GroundRoot};
use crate::robomaster::prelude::{PowerRuneRoot, Projectile, TechCoreRoot};
use crate::setup::ScanOutpost;
use crate::testing::kinematics::{MapSelection, TargetKinematicsConfig};

pub struct FlatArenaPlugin;

impl Plugin for FlatArenaPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_flat_arena);
    }
}

#[derive(Component)]
pub struct FlatArenaRoot;

#[derive(Component)]
pub struct FlatArenaFloor;

fn setup_flat_arena(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let arena_root = commands
        .spawn((
            FlatArenaRoot,
            Transform::IDENTITY,
            Visibility::Hidden,
            InheritedVisibility::HIDDEN,
        ))
        .id();

    let floor_mesh = meshes.add(Cuboid::new(80.0, 0.2, 80.0));
    let floor_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.12, 0.14, 0.17),
        perceptual_roughness: 0.85,
        reflectance: 0.2,
        ..default()
    });

    // Floor with collision (starts disabled since MatchArena is the initial default)
    let floor = commands
        .spawn((
            FlatArenaFloor,
            Mesh3d(floor_mesh),
            MeshMaterial3d(floor_material),
            Transform::from_xyz(0.0, -0.1, 0.0),
            RigidBody::Static,
            Collider::cuboid(80.0, 0.2, 80.0),
            GameLayer::environment_collision_layers(),
            ColliderDisabled,
            RigidBodyDisabled,
        ))
        .id();
    commands.entity(arena_root).add_child(floor);

    // Distance line markers (across X axis, positioned at specific Z depths)
    let distances = [
        (3.0, Color::srgb(0.2, 0.9, 0.3)),  // 3m - Bright Green
        (5.0, Color::srgb(0.0, 0.8, 1.0)),  // 5m - Bright Cyan
        (7.0, Color::srgb(1.0, 0.6, 0.1)),  // 7m - Warm Orange
        (10.0, Color::srgb(0.9, 0.2, 0.2)), // 10m - Vivid Red
    ];

    let line_mesh = meshes.add(Cuboid::new(12.0, 0.005, 0.08));

    for &(dist, color) in &distances {
        let line_mat = materials.add(StandardMaterial {
            base_color: color,
            emissive: LinearRgba::from(color) * 1.5,
            unlit: true,
            ..default()
        });

        let line = commands
            .spawn((
                Mesh3d(line_mesh.clone()),
                MeshMaterial3d(line_mat),
                Transform::from_xyz(0.0, 0.005, -dist),
            ))
            .id();
        commands.entity(arena_root).add_child(line);
    }

    // Longitudinal center line (Z direction)
    let center_line_mesh = meshes.add(Cuboid::new(0.06, 0.005, 14.0));
    let center_line_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.7, 0.7, 0.8),
        emissive: LinearRgba::new(0.7, 0.7, 0.8, 1.0) * 0.8,
        unlit: true,
        ..default()
    });
    let center_line = commands
        .spawn((
            Mesh3d(center_line_mesh),
            MeshMaterial3d(center_line_mat),
            Transform::from_xyz(0.0, 0.005, -6.0),
        ))
        .id();
    commands.entity(arena_root).add_child(center_line);
}

fn set_physics_enabled(
    commands: &mut Commands,
    entity: Entity,
    enabled: bool,
    has_collider: bool,
    has_rb: bool,
) {
    let mut ec = commands.entity(entity);
    if has_collider {
        if enabled {
            ec.remove::<ColliderDisabled>();
        } else {
            ec.insert(ColliderDisabled);
        }
    }
    if has_rb {
        if enabled {
            ec.remove::<RigidBodyDisabled>();
        } else {
            ec.insert(RigidBodyDisabled);
        }
    }
}

pub fn sync_arena_state(
    mut commands: Commands,
    config: Res<TargetKinematicsConfig>,
    mut last_map: Local<Option<MapSelection>>,
    added_colliders: Query<Entity, (Added<Collider>, Without<Projectile>, Without<DartProjectile>)>,
    mut flat_root_query: Query<&mut Visibility, With<FlatArenaRoot>>,
    flat_floor_query: Query<Entity, With<FlatArenaFloor>>,
    mut match_roots_query: Query<
        (Entity, &mut Visibility),
        (
            Or<(
                With<GroundRoot>,
                With<TechCoreRoot>,
                With<ScanOutpost>,
                With<PowerRuneRoot>,
            )>,
            Without<FlatArenaRoot>,
        ),
    >,
    children_query: Query<&Children>,
    colliders_query: Query<(), With<Collider>>,
    rb_query: Query<(), With<RigidBody>>,
) {
    let map_changed = *last_map != Some(config.selected_map);
    if !map_changed && added_colliders.is_empty() {
        return;
    }
    *last_map = Some(config.selected_map);

    let is_flat = config.selected_map == MapSelection::FlatArena;

    for mut vis in &mut flat_root_query {
        *vis = if is_flat {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    for floor_entity in &flat_floor_query {
        set_physics_enabled(
            &mut commands,
            floor_entity,
            is_flat,
            colliders_query.contains(floor_entity),
            rb_query.contains(floor_entity),
        );
    }

    let match_vis = if is_flat {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    let match_physics_enabled = !is_flat;

    for (root_entity, mut vis) in &mut match_roots_query {
        *vis = match_vis;
        set_physics_enabled(
            &mut commands,
            root_entity,
            match_physics_enabled,
            colliders_query.contains(root_entity),
            rb_query.contains(root_entity),
        );
        for descendant in children_query.iter_descendants(root_entity) {
            let has_col = colliders_query.contains(descendant);
            let has_rb = rb_query.contains(descendant);
            if has_col || has_rb {
                set_physics_enabled(
                    &mut commands,
                    descendant,
                    match_physics_enabled,
                    has_col,
                    has_rb,
                );
            }
        }
    }
}
