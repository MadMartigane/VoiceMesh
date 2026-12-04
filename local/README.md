# local/

Files that stay on Mad's machine. Trunk copies this folder into the bundle (`dist/local/`), and the page reads it at start-up.

- `config.example.json` (committed): the template of the configuration, with fake placeholders and no key.
- `config.local.json` (git-ignored): your configuration. Copy the example, then fill in your LLM engines, their keys and, if you want, the ElevenLabs key. Endpoints and keys live here. You can also edit it from the page (the "Configuration" panel) while the dev proxy runs (`just dev`, or `just proxy`): the page reads and saves it through `GET` and `PUT /v1/voicemesh/config`, and the proxy creates the file (mode 600) on the first save. The proxy loads the file at start-up; if you edit it by hand while the proxy runs, restart the proxy.
- `models/` (git-ignored): the ONNX models of the local turn-taking (Silero VAD and Pipecat Smart Turn v3), downloaded and checked by `just models`.

## Schema

All sections and fields are optional; the example shows them all.

- `elevenlabs`: `api_key` (a key, or `null`), `voice_id`, `model_id` (default `eleven_flash_v2_5`) of ElevenLabs text to speech.
- `llm`: `engines` (a list of `id`, `label`, `base_url`, `model`, `api_key`), `timeout_secs`, `system_prompt`. An OpenAI-compatible API; for Z.ai use `"base_url": "/zai-coding"`.
- `scribe`: `models`, the realtime Scribe models of the menu.
- `tts`: `provider` (`pocket` or `elevenlabs`; the page speaks with Pocket TTS until the ElevenLabs connector is written), `base_url` of Pocket TTS, `voices`.
- `turn`: `vad_model` and `smart_turn_model`, the paths of the two local models.

The proxy refuses a body that is not a JSON object, that has a wrongly typed field, an unknown `tts.provider`, or an entry the page would silently drop (a blank or duplicate id, an engine without `base_url` or `model`) (422). Unknown fields are kept and ignored; if the page reads a static file, those unusable entries are still dropped there.

`GET /v1/voicemesh/config` returns the keys in clear, with `Cache-Control: no-store`: the proxy is local and dev-only, listens on `127.0.0.1` only and answers local callers only.

Never commit `config.local.json` or a model: `.gitignore` excludes them and `just check` fails if one is tracked. The keys of `config.local.json` end up in `dist/local/`, which is git-ignored too; do not publish `dist/`.
