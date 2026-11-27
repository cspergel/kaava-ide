# Hands-on: launch profiles and the key store (2026-11-27)

A **launch profile** is a named set of environment variables that a tab starts with, like a Windows Terminal profile. It changes the environment only: `claude` still starts exactly as typed, with no argument. The default, **Your environment**, adds nothing, so a tab started with it is exactly today's. The plan is `docs/plans/2026-11-27-agent-adapters-and-profiles.md`, Part B. Its "As built" notes have the details.

## Words used here
- **Key:** an API key, such as your DeepSeek or OpenRouter key. Kaava keeps it in its **key store**, encrypted with Windows' own protection for your sign-in (DPAPI). It is never shown again: to change a key, you set it again.
- **Template:** a profile filled in with the variable names a provider documents, and a link to its page. You check the values and add your key.
- **[Safe]:** sends no prompt. **[Costs]:** sends a prompt to the provider and is billed by them.

## The templates
DeepSeek comes first.

| Template | For | Variables (key = from the key store) |
|---|---|---|
| DeepSeek | Claude Code | `ANTHROPIC_BASE_URL=https://api.deepseek.com/anthropic`, `ANTHROPIC_AUTH_TOKEN` = key, `ANTHROPIC_MODEL=deepseek-v4-pro`, `ANTHROPIC_DEFAULT_OPUS_MODEL=deepseek-v4-pro`, `ANTHROPIC_DEFAULT_SONNET_MODEL`, `ANTHROPIC_DEFAULT_HAIKU_MODEL` and `CLAUDE_CODE_SUBAGENT_MODEL` = `deepseek-flash`; removes `ANTHROPIC_API_KEY` |
| Anthropic API key, Amazon Bedrock, Google Vertex AI, Microsoft Foundry, OpenRouter, Local · Ollama, Local · LM Studio | Claude Code | as each provider documents (AC §3) |
| Codex · DeepSeek, · OpenRouter, · Bedrock, · Ollama, · LM Studio | Codex CLI (waits for its adapter) | `CODEX_HOME` = a folder of the profile's own, with a `config.toml` you see first |
| Qwen Code · DeepSeek | Qwen Code (waits) | `OPENAI_BASE_URL=https://api.deepseek.com`, `OPENAI_API_KEY` = key, `OPENAI_MODEL=deepseek-flash` |
| OpenCode · DeepSeek | OpenCode (waits) | `OPENCODE_CONFIG_CONTENT` naming DeepSeek, `DEEPSEEK_API_KEY` = key |

A template that "waits" can be read and its config copied, but a tab can't start with it until Kaava has an adapter for that CLI.

## Try it
1. **[Safe]** Open Customize → Profiles. Pick **New from template → DeepSeek**. Check that the variables are those above, and that the doc link opens DeepSeek's Claude Code page.
2. **[Safe]** Set the key: paste your DeepSeek key once. The row then shows "set" and the date, never the key. Save the profile.
3. **[Safe]** Make a template's base URL point at another host, and remove the token. Saving is refused: "Claude would send your Claude sign-in to this host".
4. **[Costs]** Start a new Claude tab with the DeepSeek profile. The tab's chip names it. Ask one short question. DeepSeek answers and bills you.
5. **[Safe]** Run `claude` in a plain tab with Your environment. It is your usual Claude, and the chip names no profile.
6. **[Safe]** Set DeepSeek as the project's default. A new tab in that folder starts with it; choosing Your environment starts one without it.
7. **[Costs]** End the DeepSeek tab and Resume it. It resumes with the DeepSeek profile. Delete the profile, and Resume asks which profile to use instead.
8. **[Safe]** In a shell tab with the DeepSeek profile, accept the one-time warning, then run `$env:ANTHROPIC_AUTH_TOKEN`. The key shows on your screen. Close Kaava and reopen it: the saved screen shows `••••` where the key was.

## What to check
- [ ] The key is never shown after it is set, anywhere in Kaava.
- [ ] A tab with Your environment behaves exactly as before.
- [ ] A saved screen, the tab's timeline and its brief never show the key (`••••` instead).
- [ ] Your own `~/.claude` folder is unchanged. Kaava only reads which variable names its `settings.json` sets, to warn when they would override a profile.

## Known limits
- A key the agent prints into its own transcript stays in that transcript. That is Claude Code's file, which Kaava never writes, though Kaava's brief of it masks the key.
- A program running as you can read a tab's environment. DPAPI protects the key at rest, not from your own programs.
- Keys under 8 characters are not masked. A key split across two lines by the program printing it is not masked either.
