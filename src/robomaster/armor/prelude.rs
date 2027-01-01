use super::collision::ArmorCollisionPlugin;
pub use crate::robomaster::armor::common::*;
pub use crate::robomaster::armor::construct::*;
pub use crate::robomaster::armor::marker::*;
pub use crate::robomaster::armor::rm2027::LED_PITCH_M;
use bevy::app::plugin_group;

plugin_group! {
    pub struct ArmorPlugins {
        :ArmorConstructorPlugin,
        :ArmorCollisionPlugin
    }
}
