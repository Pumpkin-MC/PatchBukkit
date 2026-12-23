use std::collections::HashMap;

use crate::{
    java::native_callbacks::{
        CALLBACK_CONTEXT,
        nbt::{bytes_to_tree, tree_to_bytes},
        utils::with_player,
    },
    proto::patchbukkit::{
        common::Uuid,
        itemstack::{
            GetEntityEquipmentResponse, GetPlayerEnderChestResponse, GetPlayerInventoryResponse,
            ItemStack as ProtoItemStack, SetPlayerEnderChestSlotRequest, SetPlayerEquipmentRequest,
            SetPlayerInventorySlotRequest, SetPlayerSelectedSlotRequest,
        },
    },
    wit::{
        WitEquipmentSlot, WitItemStack, WitTextComponent, enchantment_from_name,
        enchantment_to_name, to_wit_uuid,
    },
};

pub(crate) fn empty_proto_item() -> ProtoItemStack {
    ProtoItemStack {
        r#type: "minecraft:air".to_string(),
        amount: 0,
        damage: 0,
        custom_name: String::new(),
        lore: Vec::new(),
        enchantments: HashMap::new(),
        unbreakable: false,
        custom_data: Vec::new(),
        item_nbt: Vec::new(),
    }
}

pub(crate) fn wit_item_to_proto(stack: Option<&WitItemStack>) -> ProtoItemStack {
    let Some(stack) = stack else {
        return empty_proto_item();
    };
    let count = stack.get_count();
    let registry_key = stack.get_registry_key();
    if count == 0 || registry_key == "air" || registry_key == "minecraft:air" {
        return empty_proto_item();
    }

    let r#type = if registry_key.starts_with("minecraft:") {
        registry_key
    } else {
        format!("minecraft:{registry_key}")
    };
    let damage = stack.get_damage().max(0) as u32;
    let custom_name = stack
        .get_custom_name()
        .map(|c| c.get_text())
        .unwrap_or_default();
    let lore = stack
        .get_lore()
        .into_iter()
        .map(|line| line.get_text())
        .collect();
    let mut enchantments = HashMap::new();
    for enc in stack.get_enchantments() {
        let key = format!("minecraft:{}", enchantment_to_name(enc.enchantment));
        enchantments.insert(key, enc.level.max(1));
    }
    let unbreakable = stack.is_unbreakable();
    let custom_data = stack
        .get_raw_custom_data()
        .and_then(|tree| tree_to_bytes(&tree))
        .unwrap_or_default();
    let item_nbt = stack
        .to_nbt()
        .ok()
        .flatten()
        .and_then(|tree| tree_to_bytes(&tree))
        .unwrap_or_default();

    ProtoItemStack {
        r#type,
        amount: u32::from(count),
        damage,
        custom_name,
        lore,
        enchantments,
        unbreakable,
        custom_data,
        item_nbt,
    }
}

fn set_custom_data_bytes(stack: &WitItemStack, data: &[u8]) {
    if let Some(tree) = bytes_to_tree(data) {
        let _ = stack.set_raw_custom_data(&tree);
    }
}

pub(crate) fn proto_item_to_wit(proto: Option<&ProtoItemStack>) -> Option<WitItemStack> {
    let proto = proto?;
    if proto.amount == 0 || proto.r#type.is_empty() {
        return None;
    }
    let clean_type = proto
        .r#type
        .strip_prefix("minecraft:")
        .unwrap_or(&proto.r#type);
    if clean_type == "air" {
        return None;
    }

    if !proto.item_nbt.is_empty()
        && let Some(stack) =
            bytes_to_tree(&proto.item_nbt).and_then(|tree| WitItemStack::from_nbt(&tree))
    {
        if !proto.custom_data.is_empty() && stack.get_raw_custom_data().is_none() {
            set_custom_data_bytes(&stack, &proto.custom_data);
        }
        return Some(stack);
    }

    let stack = WitItemStack::new(clean_type, proto.amount.min(255) as u8);
    if proto.damage > 0 {
        stack.set_damage(proto.damage as i32);
    }
    if !proto.custom_name.is_empty() {
        stack.set_custom_name(Some(WitTextComponent::text(&proto.custom_name)));
    }
    if !proto.lore.is_empty() {
        let lines: Vec<WitTextComponent> = proto
            .lore
            .iter()
            .map(|line| WitTextComponent::text(line))
            .collect();
        stack.set_lore(lines);
    }
    for (enc_key, lvl) in &proto.enchantments {
        if let Some(enc) = enchantment_from_name(enc_key) {
            stack.add_enchantment(enc, (*lvl).max(1));
        }
    }
    if proto.unbreakable {
        stack.set_unbreakable(true);
    }
    if !proto.custom_data.is_empty() {
        set_custom_data_bytes(&stack, &proto.custom_data);
    }
    Some(stack)
}

pub fn ffi_native_bridge_get_player_inventory_impl(
    request: Uuid,
) -> Option<GetPlayerInventoryResponse> {
    with_player(Some(&request), |player| {
        let inv = player.get_inventory();
        let selected_slot = u32::from(inv.get_selected_slot());
        let main_inventory = inv
            .get_storage_contents()
            .iter()
            .map(|opt| wit_item_to_proto(opt.as_ref()))
            .collect();

        GetPlayerInventoryResponse {
            main_inventory,
            selected_slot,
            off_hand: Some(wit_item_to_proto(inv.get_off_hand().as_ref())),
            helmet: Some(wit_item_to_proto(inv.get_helmet().as_ref())),
            chestplate: Some(wit_item_to_proto(inv.get_chestplate().as_ref())),
            leggings: Some(wit_item_to_proto(inv.get_leggings().as_ref())),
            boots: Some(wit_item_to_proto(inv.get_boots().as_ref())),
        }
    })
}

pub fn ffi_native_bridge_set_player_inventory_slot_impl(
    request: SetPlayerInventorySlotRequest,
) -> Option<()> {
    let slot = request.slot;
    let item = proto_item_to_wit(request.item.as_ref());

    with_player(request.uuid.as_ref(), |player| {
        let inv = player.get_inventory();
        if slot < 36 {
            inv.as_inventory().set_item(slot, item);
        } else {
            match slot {
                36 => inv.set_boots(item),
                37 => inv.set_leggings(item),
                38 => inv.set_chestplate(item),
                39 => inv.set_helmet(item),
                40 => inv.set_off_hand(item),
                _ => {}
            }
        }
        inv.sync();
    })
}

pub fn ffi_native_bridge_set_player_selected_slot_impl(
    request: SetPlayerSelectedSlotRequest,
) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        if request.slot < 9 {
            player.get_inventory().set_selected_slot(request.slot as u8);
        }
    })
}

pub fn ffi_native_bridge_set_player_equipment_impl(
    request: SetPlayerEquipmentRequest,
) -> Option<()> {
    let slot_type = request.slot_type;

    if let Some(()) = with_player(request.uuid.as_ref(), |player| {
        let item = proto_item_to_wit(request.item.as_ref());
        let inv = player.get_inventory();
        match slot_type {
            0 => inv.set_main_hand(item),
            1 => inv.set_off_hand(item),
            2 => inv.set_boots(item),
            3 => inv.set_leggings(item),
            4 => inv.set_chestplate(item),
            5 => inv.set_helmet(item),
            _ => {}
        }
        inv.sync();
    }) {
        return Some(());
    }

    // Fallback: non-player living entities
    let ctx = CALLBACK_CONTEXT.get()?;
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let eq_slot = match slot_type {
        0 => WitEquipmentSlot::MainHand,
        1 => WitEquipmentSlot::OffHand,
        2 => WitEquipmentSlot::Feet,
        3 => WitEquipmentSlot::Legs,
        4 => WitEquipmentSlot::Chest,
        5 => WitEquipmentSlot::Head,
        _ => return Some(()),
    };

    let wit_uuid = to_wit_uuid(target_uuid);
    for world in ctx.server.get_all_worlds() {
        if let Some(entity) = world.get_entity_by_uuid(wit_uuid)
            && let Some(living) = entity.as_living()
        {
            let item = proto_item_to_wit(request.item.as_ref());
            living.set_equipment(eq_slot, item);
            return Some(());
        }
    }

    None
}

pub fn ffi_native_bridge_get_entity_equipment_impl(
    request: Uuid,
) -> Option<GetEntityEquipmentResponse> {
    if let Some(resp) = with_player(Some(&request), |player| {
        let inv = player.get_inventory();
        GetEntityEquipmentResponse {
            main_hand: Some(wit_item_to_proto(inv.get_main_hand().as_ref())),
            off_hand: Some(wit_item_to_proto(inv.get_off_hand().as_ref())),
            helmet: Some(wit_item_to_proto(inv.get_helmet().as_ref())),
            chestplate: Some(wit_item_to_proto(inv.get_chestplate().as_ref())),
            leggings: Some(wit_item_to_proto(inv.get_leggings().as_ref())),
            boots: Some(wit_item_to_proto(inv.get_boots().as_ref())),
        }
    }) {
        return Some(resp);
    }

    let ctx = CALLBACK_CONTEXT.get()?;
    let target_uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let wit_uuid = to_wit_uuid(target_uuid);
    for world in ctx.server.get_all_worlds() {
        if let Some(entity) = world.get_entity_by_uuid(wit_uuid)
            && let Some(living) = entity.as_living()
        {
            return Some(GetEntityEquipmentResponse {
                main_hand: Some(wit_item_to_proto(
                    living.get_equipment(WitEquipmentSlot::MainHand).as_ref(),
                )),
                off_hand: Some(wit_item_to_proto(
                    living.get_equipment(WitEquipmentSlot::OffHand).as_ref(),
                )),
                helmet: Some(wit_item_to_proto(
                    living.get_equipment(WitEquipmentSlot::Head).as_ref(),
                )),
                chestplate: Some(wit_item_to_proto(
                    living.get_equipment(WitEquipmentSlot::Chest).as_ref(),
                )),
                leggings: Some(wit_item_to_proto(
                    living.get_equipment(WitEquipmentSlot::Legs).as_ref(),
                )),
                boots: Some(wit_item_to_proto(
                    living.get_equipment(WitEquipmentSlot::Feet).as_ref(),
                )),
            });
        }
    }

    None
}

pub fn ffi_native_bridge_get_player_ender_chest_impl(
    request: Uuid,
) -> Option<GetPlayerEnderChestResponse> {
    with_player(Some(&request), |player| {
        let items = player
            .get_ender_chest()
            .get_all_items()
            .iter()
            .map(|opt| wit_item_to_proto(opt.as_ref()))
            .collect();
        GetPlayerEnderChestResponse { items }
    })
}

pub fn ffi_native_bridge_set_player_ender_chest_slot_impl(
    request: SetPlayerEnderChestSlotRequest,
) -> Option<()> {
    let slot = request.slot;
    let item = proto_item_to_wit(request.item.as_ref());
    with_player(request.uuid.as_ref(), |player| {
        if slot < 27 {
            player.get_ender_chest().set_item(slot, item);
        }
    })
}

pub fn ffi_native_bridge_clear_player_ender_chest_impl(request: Uuid) -> Option<()> {
    with_player(Some(&request), |player| {
        player.get_ender_chest().clear();
    })
}

pub fn ffi_native_bridge_clear_player_inventory_impl(request: Uuid) -> Option<()> {
    with_player(Some(&request), |player| {
        let inv = player.get_inventory();
        inv.clear_all();
        inv.sync();
    })
}
