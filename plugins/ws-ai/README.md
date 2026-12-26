# ws-ai

Standalone AI plugin for `ws`, maintained in `WeenSpace/ws-ai`. It has its own
Cargo manifest, lockfile, tests, and release workflow.

After a release is published:

```sh
ws plugin install ai --latest
ws ai agent generate principal-reviewer --industry software --role reviewer
ws -w ./project ai agent copy principal-reviewer --target claude
ws ai skill add reviewing ./review-skill
ws -w ./project ai skill copy reviewing --target copilot
ws ai rule add testing ./testing.md
ws -w ./project ai rule copy testing --target cursor
```

`ws ai agent --help`, `ws ai skill --help`, and `ws ai rule --help` show
available commands. Agent generation is local and does not call an AI model.
Existing `ws agent` catalogs and exports are compatible with `ws ai agent`.

Skill sources are directories containing `SKILL.md`; bundled files are copied
unchanged. Rule sources are plain Markdown without frontmatter. `--catalog DIR`
overrides the local skill/rule catalog, and `--agent-home DIR` overrides the
agent catalog. Items are never overwritten.

| Target | Skill destination | Rule destination |
| --- | --- | --- |
| Claude | `.claude/skills/<name>/` | `.claude/rules/<name>.md` |
| Codex | `.agents/skills/<name>/` | `AGENTS.md` |
| Copilot | `.github/skills/<name>/` | `.github/instructions/<name>.instructions.md` |
| Gemini | `.gemini/skills/<name>/` | `GEMINI.md` |
| Cursor | `.cursor/skills/<name>/` | `.cursor/rules/<name>.mdc` |

Codex and Gemini rules require manual merging when their destination file
already exists. Agent targets include Copilot and Claude agent profiles;
Cursor, Gemini, and Codex exports have different semantics, as shown by
`ws ai agent copy --help`.

Build and test independently with `cargo test --locked`. The release workflow
publishes raw assets named `ws-plugin-ai-<rust-target>` with `.exe` on Windows;
the host verifies the GitHub-provided SHA-256 digest before installation.
Review imported content and trust the plugin publisher before use.
