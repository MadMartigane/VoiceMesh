# local/

Files that stay on Mad's machine. Trunk copies this folder into the bundle (`dist/local/`), and the page reads it at start-up.

- `config.example.json` (committed): the template of the configuration, with fake placeholders and no key.
- `config.local.json` (git-ignored): your configuration. Copy the example, then fill in your LLM engines, their keys and, if you want, the ElevenLabs key. Endpoints and keys live here, not in the interface.
- `models/` (git-ignored): the ONNX models of the local turn-taking (Silero VAD and Pipecat Smart Turn v3), downloaded and checked by `just models`.

Never commit `config.local.json` or a model: `.gitignore` excludes them and `just check` fails if one is tracked. The keys of `config.local.json` end up in `dist/local/`, which is git-ignored too; do not publish `dist/`.
