use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

struct EnumSpec {
    file: &'static str,
    wit_enum: &'static str,
    rust_type: &'static str,
    fn_prefix: &'static str,
    normalize_dots_to_kebab: bool,
    emit_all_const: bool,
}

const SPECS: &[EnumSpec] = &[
    EnumSpec {
        file: "sounds.wit",
        wit_enum: "sound",
        rust_type: "crate::wit::pumpkin::plugin::sounds::Sound",
        fn_prefix: "sound",
        normalize_dots_to_kebab: true,
        emit_all_const: false,
    },
    EnumSpec {
        file: "sounds.wit",
        wit_enum: "sound-category",
        rust_type: "crate::wit::pumpkin::plugin::sounds::SoundCategory",
        fn_prefix: "sound_category",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
    EnumSpec {
        file: "particles.wit",
        wit_enum: "particle",
        rust_type: "crate::wit::pumpkin::plugin::particles::Particle",
        fn_prefix: "particle",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
    EnumSpec {
        file: "entity-types.wit",
        wit_enum: "entity-type",
        rust_type: "crate::wit::pumpkin::plugin::entity_types::EntityType",
        fn_prefix: "entity_type",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
    EnumSpec {
        file: "biomes.wit",
        wit_enum: "biome",
        rust_type: "crate::wit::pumpkin::plugin::biomes::Biome",
        fn_prefix: "biome",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
    EnumSpec {
        file: "game-rules.wit",
        wit_enum: "game-rule",
        rust_type: "crate::wit::pumpkin::plugin::game_rules::GameRule",
        fn_prefix: "game_rule",
        normalize_dots_to_kebab: false,
        emit_all_const: true,
    },
    EnumSpec {
        file: "status-effect.wit",
        wit_enum: "status-effect-type",
        rust_type: "crate::wit::pumpkin::plugin::status_effect::StatusEffectType",
        fn_prefix: "status_effect",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
    EnumSpec {
        file: "attributes.wit",
        wit_enum: "attribute",
        rust_type: "crate::wit::pumpkin::plugin::attributes::Attribute",
        fn_prefix: "attribute",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
    EnumSpec {
        file: "enchantments.wit",
        wit_enum: "enchantment",
        rust_type: "crate::wit::pumpkin::plugin::enchantments::Enchantment",
        fn_prefix: "enchantment",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
    EnumSpec {
        file: "common.wit",
        wit_enum: "entity-pose",
        rust_type: "crate::wit::pumpkin::plugin::common::EntityPose",
        fn_prefix: "entity_pose",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
    EnumSpec {
        file: "damage-types.wit",
        wit_enum: "damage-type",
        rust_type: "crate::wit::pumpkin::plugin::damage_types::DamageType",
        fn_prefix: "damage_type",
        normalize_dots_to_kebab: false,
        emit_all_const: false,
    },
];

fn parse_wit_enum(contents: &str, enum_name: &str) -> Vec<String> {
    let header = format!("enum {enum_name}");
    let mut in_enum = false;
    let mut variants = Vec::new();
    for raw_line in contents.lines() {
        let line = raw_line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if !in_enum {
            if let Some(rest) = line.strip_prefix(&header)
                && (rest.starts_with('{') || rest.starts_with(char::is_whitespace))
                && rest.contains('{')
            {
                in_enum = true;
            }
            continue;
        }
        if line.starts_with('}') {
            break;
        }
        let item = line.trim_end_matches(',').trim();
        if !item.is_empty() {
            variants.push(item.trim_start_matches('%').to_string());
        }
    }
    assert!(
        !variants.is_empty(),
        "Failed to parse WIT enum `{enum_name}`"
    );
    variants
}

fn kebab_to_upper_camel(kebab: &str) -> String {
    let mut out = String::with_capacity(kebab.len());
    for part in kebab.split('-') {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

pub fn setup_wit_enums(base: &Path) {
    let wit_dir = base.join("../../Pumpkin/crates/pumpkin-plugin-wit/v0.2");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut code = String::with_capacity(128 * 1024);

    let mut seen_files = std::collections::HashSet::new();
    for spec in SPECS {
        let path = wit_dir.join(spec.file);
        if seen_files.insert(spec.file) {
            println!("cargo::rerun-if-changed={}", path.display());
        }
        let contents = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("Failed to read {}: {e}", path.display()));
        let variants = parse_wit_enum(&contents, spec.wit_enum);

        let rust_ty = spec.rust_type;
        let prefix = spec.fn_prefix;

        // `*_from_name`
        let _ = writeln!(
            code,
            "#[allow(dead_code)]\npub fn {prefix}_from_name(name: &str) -> Option<{rust_ty}> {{"
        );
        if spec.normalize_dots_to_kebab {
            code.push_str(
                "    let clean = name.strip_prefix(\"minecraft:\").unwrap_or(name).to_ascii_lowercase().replace(['.', '_'], \"-\");\n",
            );
            code.push_str("    match clean.as_str() {\n");
            for v in &variants {
                let camel = kebab_to_upper_camel(v);
                let _ = writeln!(code, "        \"{v}\" => Some({rust_ty}::{camel}),");
            }
        } else {
            code.push_str(
                "    let clean = name.strip_prefix(\"minecraft:\").unwrap_or(name).to_ascii_lowercase().replace('-', \"_\");\n",
            );
            code.push_str("    match clean.as_str() {\n");
            for v in &variants {
                let snake = v.replace('-', "_");
                let camel = kebab_to_upper_camel(v);
                let _ = writeln!(code, "        \"{snake}\" => Some({rust_ty}::{camel}),");
            }
        }
        code.push_str("        _ => None,\n    }\n}\n\n");

        // `*_to_name`
        let _ = writeln!(
            code,
            "#[allow(dead_code)]\npub const fn {prefix}_to_name(val: {rust_ty}) -> &'static str {{\n    match val {{"
        );
        for v in &variants {
            let snake = v.replace('-', "_");
            let camel = kebab_to_upper_camel(v);
            let _ = writeln!(code, "        {rust_ty}::{camel} => \"{snake}\",");
        }
        code.push_str("    }\n}\n\n");

        if spec.emit_all_const {
            let const_name = format!("ALL_{}", prefix.to_ascii_uppercase());
            let _ = writeln!(
                code,
                "#[allow(dead_code)]\npub const {const_name}: &[({rust_ty}, &str)] = &["
            );
            for v in &variants {
                let snake = v.replace('-', "_");
                let camel = kebab_to_upper_camel(v);
                let _ = writeln!(code, "    ({rust_ty}::{camel}, \"{snake}\"),");
            }
            code.push_str("];\n\n");
        }
    }

    fs::write(out_dir.join("wit_enums.rs"), code).expect("Failed to write wit_enums.rs");
}
