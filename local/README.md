# local/

Files that stay on Mad's machine. Trunk copies this folder into the bundle (`dist/local/`), and the page reads it at start-up.

- `config.example.json` (committed): the template of the configuration, with fake placeholders and no key.
- `config.local.json` (git-ignored): your configuration. Copy the example, then fill in your LLM engines, their keys and, if you want, the ElevenLabs key (`providers.elevenlabs.api_key`). Endpoints and keys live here. You can also edit it from the page (the "Configuration" panel) while the dev proxy runs (`just dev`, or `just proxy`): the page reads and saves it through `GET` and `PUT /v1/voicemesh/config`, and the proxy creates the file (mode 600) on the first save. The proxy loads the file at start-up; if you edit it by hand while the proxy runs, restart the proxy.
- `models/` (git-ignored): the ONNX models of the local turn-taking (Silero VAD and Pipecat Smart Turn v3), downloaded and checked by `just models`.

## Schema

All sections and fields are optional; the example shows them all.

- `providers`: the settings of the connectors the page knows (the providers themselves are defined in the code).
  - `providers.elevenlabs`: `api_key` (a key or `null`, shared by Scribe and ElevenLabs text to speech; without it the page field is used), `voice_id` (default voice), `model_id` (default TTS model, `eleven_flash_v2_5`), `stt_models` (Scribe models added to the built-in `scribe_v3_live` and `scribe_v2_realtime`; an entry with a built-in id replaces it). The ElevenLabs TTS models and voices come from its API (`GET /v1/models`: French TTS models only, deprecated and Text-to-Dialogue-only models hidden; `GET /v2/voices`: "My voices").
  - `providers.pocket`: `base_url` (default `/pocket-tts`), `voices` (added to the built-in Pocket TTS catalogue; an entry with a built-in id replaces it).
- `llm`: `engines` (a list of `id`, `label`, `base_url`, `model`, `api_key`), `timeout_secs`, `system_prompt`. An OpenAI-compatible API; for Z.ai use `"base_url": "/zai-coding"`.
- `tts`: `provider` (`pocket` or `elevenlabs`), the TTS provider selected while the page has no saved choice; an unknown value is an error.
- `turn`: `vad_model` and `smart_turn_model`, the paths of the two local models.

The old locations `elevenlabs.api_key`, `elevenlabs.voice_id`, `elevenlabs.model_id`, `scribe.models`, `tts.base_url` and `tts.voices` are still read when the new location is absent.

The proxy refuses a body that is not a JSON object, that has a wrongly typed field, an unknown `tts.provider`, or an entry the page would silently drop (a blank or duplicate id in `scribe.models`, `tts.voices`, `providers.elevenlabs.stt_models` or `providers.pocket.voices`, an engine without `base_url` or `model`) (422). Unknown fields are kept and ignored; if the page reads a static file, those unusable entries are still dropped there.

`GET /v1/voicemesh/config` returns the keys in clear, with `Cache-Control: no-store`: the proxy is local and dev-only, listens on `127.0.0.1` only and answers local callers only.

Never commit `config.local.json` or a model: `.gitignore` excludes them and `just check` fails if one is tracked. The keys of `config.local.json` end up in `dist/local/`, which is git-ignored too; do not publish `dist/`.
