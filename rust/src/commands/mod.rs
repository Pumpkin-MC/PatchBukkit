use std::collections::HashMap;
use std::sync::{
    LazyLock, RwLock,
    atomic::{AtomicU32, Ordering},
};

use tokio::sync::{mpsc, oneshot};

use crate::{
    java::jvm::commands::{JvmCommand, Location, Rotation},
    wit::{
        WitArg, WitArgumentType, WitCommand, WitCommandError, WitCommandNode, WitCommandSender,
        WitCommandSenderType, WitCommandSuggestion, WitCommandSuggestions, WitConsumedArgs,
        WitContext, WitServer, WitStringType, WitSuggestionRequest, WitTextComponent,
        cmd_perm_level_to_i32, from_wit_uuid,
    },
};

const ARG_ANY: &str = "any";

struct RegisteredCommand {
    cmd_name: String,
    command_tx: mpsc::Sender<JvmCommand>,
}

static NEXT_COMMAND_ID: AtomicU32 = AtomicU32::new(1);
static COMMAND_REGISTRY: LazyLock<RwLock<HashMap<u32, RegisteredCommand>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

#[derive(Clone, Debug)]
pub struct TabSuggestion {
    pub suggestion: String,
    pub tooltip: Option<String>,
}

impl TabSuggestion {
    #[must_use]
    pub fn new(suggestion: String, tooltip: Option<String>) -> Self {
        Self {
            suggestion,
            tooltip,
        }
    }
}

#[derive(Clone)]
pub enum SimpleCommandSender {
    Console,
    /// UUID, Name, is_op
    Player(String, String, bool),
}

impl SimpleCommandSender {
    #[must_use]
    pub fn from_wit(sender: &WitCommandSender) -> Self {
        match sender.get_command_sender_type() {
            WitCommandSenderType::Player(player) => {
                let is_op = cmd_perm_level_to_i32(sender.permission_level()) >= 2;
                let uuid = from_wit_uuid(player.get_id()).to_string();
                let name = player.get_name();
                Self::Player(uuid, name, is_op)
            }
            WitCommandSenderType::Console
            | WitCommandSenderType::Rcon
            | WitCommandSenderType::CommandBlock(_)
            | WitCommandSenderType::Dummy => Self::Console,
        }
    }
}

pub fn register_java_wit_command(
    context: &WitContext,
    primary_name: String,
    alias_names: &[String],
    description: &str,
    permission: &str,
    command_tx: mpsc::Sender<JvmCommand>,
) {
    let handler_id = NEXT_COMMAND_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut reg) = COMMAND_REGISTRY.write() {
        reg.insert(
            handler_id,
            RegisteredCommand {
                cmd_name: primary_name.clone(),
                command_tx,
            },
        );
    }

    let mut names = Vec::with_capacity(1 + alias_names.len());
    names.push(primary_name);
    names.extend(alias_names.iter().cloned());

    let cmd = WitCommand::new(&names, description);
    cmd.execute_with_handler_id(handler_id);

    let any_node =
        WitCommandNode::argument(ARG_ANY, &WitArgumentType::String(WitStringType::Greedy));
    any_node.suggest_with_handler_id(handler_id);
    any_node.execute_with_handler_id(handler_id);
    cmd.then(any_node);

    context.register_command(cmd, permission);
}

pub fn handle_wit_command(
    command_id: u32,
    sender: &WitCommandSender,
    _server: &WitServer,
    args: &WitConsumedArgs,
) -> Result<i32, WitCommandError> {
    let (cmd_name, command_tx) = {
        let reg = COMMAND_REGISTRY
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(entry) = reg.get(&command_id) else {
            return Ok(0);
        };
        (entry.cmd_name.clone(), entry.command_tx.clone())
    };

    // The command line always gets a leading `/` prefix. The Java side strips exactly one, so
    // commands whose name itself starts with `/` (WorldEdit's `//wand`) keep theirs.
    let extra = match args.get_value(ARG_ANY) {
        WitArg::Simple(s) | WitArg::Msg(s) if !s.is_empty() => Some(s),
        _ => None,
    };
    let full_command = match extra {
        Some(msg) => format!("/{cmd_name} {msg}"),
        None => format!("/{cmd_name}"),
    };

    let command_sender = SimpleCommandSender::from_wit(sender);

    if let Some(res) = crate::java::jvm::worker::trigger_command_direct(
        full_command.clone(),
        command_sender.clone(),
    ) {
        if let Err(e) = res {
            tracing::error!("Failed to execute Java command directly: {e}");
            return Ok(0);
        }
        return Ok(1);
    }

    let (tx, rx) = oneshot::channel();
    if let Err(e) = command_tx.blocking_send(JvmCommand::TriggerCommand {
        full_command,
        respond_to: tx,
        command_sender,
    }) {
        tracing::error!("Failed to send command to JVM worker: {e}");
        return Ok(0);
    }

    let _ = rx.blocking_recv();
    Ok(1)
}

pub fn handle_wit_command_suggestion(
    handler_id: u32,
    sender: &WitCommandSender,
    _server: &WitServer,
    request: WitSuggestionRequest,
) -> WitCommandSuggestions {
    let command_tx = {
        let reg = COMMAND_REGISTRY
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reg.get(&handler_id).map(|entry| entry.command_tx.clone())
    };

    let Some(command_tx) = command_tx else {
        return WitCommandSuggestions {
            start: request.start,
            length: request.remaining.len() as u32,
            values: Vec::new(),
        };
    };

    let location = if let Some(world) = sender.world() {
        let (x, y, z) = sender.position().unwrap_or((0.0, 0.0, 0.0));
        let rotation = sender
            .as_player()
            .map(|player| Rotation::new(player.get_yaw(), player.get_pitch()));
        Some(Location::new(
            from_wit_uuid(world.get_uuid()),
            x,
            y,
            z,
            rotation,
        ))
    } else {
        None
    };

    let command_sender = SimpleCommandSender::from_wit(sender);
    let full_command = request.input.clone();

    let res = if let Some(direct_res) = crate::java::jvm::worker::get_tab_complete_direct(
        command_sender.clone(),
        full_command.clone(),
        location,
    ) {
        direct_res
    } else {
        let (tx, rx) = oneshot::channel();
        if let Err(e) = command_tx.blocking_send(JvmCommand::GetCommandTabComplete {
            command_sender,
            full_command,
            respond_to: tx,
            location,
        }) {
            tracing::warn!("Failed to send tab complete to JVM worker: {e}");
            None
        } else {
            rx.blocking_recv().unwrap_or(None)
        }
    };

    let values = res
        .unwrap_or_default()
        .into_iter()
        .map(|item| WitCommandSuggestion {
            value: item.suggestion,
            tooltip: item.tooltip.map(|t| WitTextComponent::text(&t)),
        })
        .collect();

    WitCommandSuggestions {
        start: request.start,
        length: request.remaining.len() as u32,
        values,
    }
}
