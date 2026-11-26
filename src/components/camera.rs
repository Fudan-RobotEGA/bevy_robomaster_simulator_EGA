use bevy::prelude::*;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[derive(Component)]
pub struct MainCamera {
    pub follow_offset: Vec3,
}

#[derive(Resource, PartialEq, Deref, DerefMut)]
pub struct CameraMode(pub FollowingType);

impl Default for CameraMode {
    fn default() -> Self {
        Self(FollowingType::Robot)
    }
}

#[derive(Resource, Deref, DerefMut)]
pub struct SubscribeAutoAim(pub AtomicBool);

#[derive(Resource, Default)]
pub struct AutoAimFireAdvice {
    fire: bool,
    received_at: Option<Duration>,
}

impl AutoAimFireAdvice {
    const TIMEOUT: Duration = Duration::from_millis(300);

    pub fn update(&mut self, fire: bool, now: Duration) {
        self.fire = fire;
        self.received_at = Some(now);
    }

    pub fn clear(&mut self) {
        self.fire = false;
        self.received_at = None;
    }

    pub fn is_firing(&self, now: Duration) -> bool {
        self.fire
            && self
                .received_at
                .is_some_and(|received_at| now.saturating_sub(received_at) <= Self::TIMEOUT)
    }
}

#[derive(PartialEq, Clone, Copy)]
pub enum FollowingType {
    Free,
    Robot,
    ThirdPerson,
}
