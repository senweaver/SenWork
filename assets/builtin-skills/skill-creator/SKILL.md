---
name: skill-creator
description: Create production-ready reusable skills from a user's goal, validate the manifest and write the result to the user's skills directory.
version: 1.0.0
alwaysApply: false
---

# Skill creator

Use this skill when the user asks to create a reusable skill.

## Workflow

1. Clarify the skill's purpose, trigger conditions, required inputs, expected outputs and constraints.
2. Choose a stable ASCII kebab-case name with no path separators.
3. Keep the instructions focused on one repeatable capability and avoid unrelated behavior.
4. Create `SKILL.md` with YAML frontmatter containing `name`, `description`, `version` and `alwaysApply`, followed by actionable instructions.
5. Validate that the name, description and instructions are non-empty and that the file does not contain secrets or unsafe path operations.
6. Save the draft in a temporary skill directory inside the active workspace, then install it with `sen skills install <draft-directory>` so the existing security audit runs before it is copied into the user skills directory.
7. Report the exact installed path, name, description and usage triggers.

## Quality rules

The generated skill must be specific enough for another assistant to follow without hidden context. Prefer ordered steps, explicit inputs and outputs, safety constraints and a short example. Do not leave template placeholders, TODO markers or claims that work was completed when it was not.
