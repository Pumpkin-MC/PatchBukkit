use crate::{
    java::native_callbacks::utils::with_player,
    proto::patchbukkit::{
        abilities::{Abilities, SetAbilitiesRequest, SetAbilitiesResponse},
        common::Uuid,
    },
    wit::WitPlayerAbilities,
};

pub fn ffi_native_bridge_get_abilities_impl(request: Uuid) -> Option<Abilities> {
    with_player(Some(&request), |player| {
        let a = player.get_abilities();
        Abilities {
            invulnerable: a.invulnerable,
            flying: a.flying,
            allow_flying: a.allow_flying,
            creative: a.creative,
            allow_modify_world: a.allow_modify_world,
            fly_speed: a.fly_speed,
            walk_speed: a.walk_speed,
        }
    })
}

pub fn ffi_native_bridge_set_abilities_impl(
    request: SetAbilitiesRequest,
) -> Option<SetAbilitiesResponse> {
    let abilities = request.abilities?;
    with_player(request.uuid.as_ref(), |player| {
        player.set_abilities(WitPlayerAbilities {
            invulnerable: abilities.invulnerable,
            flying: abilities.flying,
            allow_flying: abilities.allow_flying,
            creative: abilities.creative,
            allow_modify_world: abilities.allow_modify_world,
            fly_speed: abilities.fly_speed,
            walk_speed: abilities.walk_speed,
        });
        SetAbilitiesResponse { success: true }
    })
}
