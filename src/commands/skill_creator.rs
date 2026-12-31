use super::registry::{CommandCategory, CommandContext, CommandResult, StaticSlashCommand};

inventory::submit!(StaticSlashCommand {
    name: "skill-creator",
    aliases: &["create-skill"],
    description: "Create a reusable skill with the built-in skill-creator workflow",
    usage: "/skill-creator [skill goal]",
    category: CommandCategory::Skills,
    hidden: false,
    requires_interactive: false,
    remote_safe: true,
    handler: make_handler!(handle_skill_creator),
});

pub async fn handle_skill_creator(ctx: CommandContext) -> CommandResult {
    let goal = ctx.args.join(" ").trim().to_string();
    let request = if goal.is_empty() {
        "Ask me what skill I want to create, then produce it.".to_string()
    } else {
        format!("Create a skill for this goal: {goal}")
    };
    CommandResult::ok_with_followup(
        "The built-in skill-creator workflow is active.",
        format!(
            "Use the built-in `skill-creator` skill. {request} Follow its complete workflow: clarify the purpose and trigger conditions, define the smallest reusable instructions, create a valid SKILL.md with YAML frontmatter, validate its name and content, save the draft in a temporary skill directory inside the active workspace, and ask the user to confirm before running `sen skills install <draft-directory>`. Let that command perform its security audit and installation; do not write directly to the user's skills directory. Report the exact installed path and a concise summary. Do not create placeholder content."
        ),
    )
}
