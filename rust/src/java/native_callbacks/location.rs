use crate::{
    java::native_callbacks::{CALLBACK_CONTEXT, utils::with_player},
    proto::patchbukkit::common::{Location, Uuid, Vec3, World},
    wit::{from_wit_uuid, to_wit_uuid},
};

#[repr(C)]
pub struct Vec3FFI {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub fn ffi_native_bridge_get_location_impl(entity_uuid: Uuid) -> Option<Location> {
    if let Some(loc) = with_player(Some(&entity_uuid), |player| {
        let (x, y, z) = player.get_position();
        let world_uuid = from_wit_uuid(player.get_world().get_uuid());
        Location {
            world: Some(World {
                uuid: Some(Uuid {
                    value: world_uuid.to_string(),
                }),
            }),
            position: Some(Vec3 { x, y, z }),
            yaw: player.get_yaw(),
            pitch: player.get_pitch(),
        }
    }) {
        return Some(loc);
    }

    let ctx = CALLBACK_CONTEXT.get()?;
    let uuid = uuid::Uuid::parse_str(&entity_uuid.value).ok()?;
    let wit_uuid = to_wit_uuid(uuid);

    for world in ctx.server.get_all_worlds() {
        if let Some(entity) = world.get_entity_by_uuid(wit_uuid) {
            let (x, y, z) = entity.get_position();
            let world_uuid = from_wit_uuid(entity.get_world().get_uuid());
            return Some(Location {
                world: Some(World {
                    uuid: Some(Uuid {
                        value: world_uuid.to_string(),
                    }),
                }),
                position: Some(Vec3 { x, y, z }),
                yaw: entity.get_yaw(),
                pitch: entity.get_pitch(),
            });
        }
    }

    None
}
