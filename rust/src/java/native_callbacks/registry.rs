use crate::{
    java::native_callbacks::CALLBACK_CONTEXT,
    proto::patchbukkit::registry::{
        GetRegistryDataRequest, GetRegistryDataResponse, RegistryType, SoundEvent,
        SoundEventRegistryData, get_registry_data_response::Registry,
    },
};

pub fn ffi_native_bridge_get_registry_data_impl(
    request: GetRegistryDataRequest,
) -> Option<GetRegistryDataResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let registry = match request.registry {
        val if val == RegistryType::SoundEvent as i32 => {
            let sounds = ctx
                .server
                .list_sounds()
                .into_iter()
                .map(|s| SoundEvent {
                    id: s.id,
                    name: s.name,
                })
                .collect();
            Registry::SoundEvent(SoundEventRegistryData {
                sound_events: sounds,
            })
        }
        _ => return None,
    };

    Some(GetRegistryDataResponse {
        registry: Some(registry),
    })
}
