use rand::{RngExt, rng};

use crate::{
    java::native_callbacks::{CALLBACK_CONTEXT, utils::with_player},
    proto::patchbukkit::sound::{PlayerEntityPlaySoundRequest, PlayerPlaySoundRequest},
    wit::{WitSound, WitSoundCategory, sound_category_from_name, sound_from_name, to_wit_uuid},
};

pub(crate) fn resolve_sound(name: &str) -> Option<WitSound> {
    sound_from_name(name)
}

pub(crate) fn resolve_sound_category(category: &str) -> WitSoundCategory {
    sound_category_from_name(category).unwrap_or(WitSoundCategory::Master)
}

pub fn ffi_native_bridge_player_entity_play_sound_impl(
    request: PlayerEntityPlaySoundRequest,
) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let entity_uuid = uuid::Uuid::parse_str(&request.entity_uuid?.value).ok()?;
    let wit_entity_uuid = to_wit_uuid(entity_uuid);

    let sound = request.sound?;
    let wit_sound = resolve_sound(&sound.name)?;
    let category = resolve_sound_category(&sound.category);

    let seed = request.seed.unwrap_or_else(|| rng().random::<i64>());

    let entity_id = if let Some(target_player) = ctx.server.get_player_by_uuid(wit_entity_uuid) {
        target_player.as_entity().get_id() as i32
    } else {
        let entity = ctx
            .server
            .get_all_worlds()
            .into_iter()
            .find_map(|world| world.get_entity_by_uuid(wit_entity_uuid))?;
        entity.get_id() as i32
    };

    with_player(request.player_uuid.as_ref(), |player| {
        player.play_entity_sound(
            entity_id,
            wit_sound,
            category,
            request.volume,
            request.pitch,
            seed,
        );
    })
}

pub fn ffi_native_bridge_player_play_sound_impl(request: PlayerPlaySoundRequest) -> Option<()> {
    let sound = request.sound?;
    let wit_sound = resolve_sound(&sound.name)?;
    let category = resolve_sound_category(&sound.category);

    let seed = request.seed.unwrap_or_else(|| rng().random::<i64>());

    let position = request.location?.position?;

    with_player(request.player_uuid.as_ref(), |player| {
        player.play_sound_at_with_seed(
            (position.x, position.y, position.z),
            wit_sound,
            category,
            request.volume,
            request.pitch,
            seed,
        );
    })
}
