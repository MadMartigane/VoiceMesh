# VoiceMesh, jalon 1 : micro vers Scribe v3 Live, transcription à l'écran
Pas de LLM ni de TTS. Pas de repo ni de commit pour l'instant. Stack alignée sur coach-tools : Rust, Leptos CSR, Trunk.

## Fichiers (un seul crate pour le jalon)
- `Cargo.toml` : leptos (csr), wasm-bindgen, wasm-bindgen-futures, web-sys (MediaDevices, AudioContext, AudioWorkletNode, WebSocket, Storage), serde/serde_json, base64, gloo-net
- `index.html` : point d'entrée Trunk, avec copie de `pcm-worklet.js`
- `pcm-worklet.js` : ~30 lignes de JS, seule exception (comme sw.js dans coach-tools) ; convertit le micro en PCM 16 bits 16 kHz mono
- `src/main.rs` : montage de l'app
- `src/settings.rs` : saisie de la clé ElevenLabs, en clair dans localStorage pour ce jalon (le chiffrement viendra avec la page d'admin)
- `src/token.rs` : `POST https://api.elevenlabs.io/v1/single-use-token/realtime_scribe`, en-tête `xi-api-key`, renvoie `{ "token": "sutkn_..." }` (valable 15 min, à usage unique)
- `src/mic.rs` : getUserMedia, AudioContext, branchement du worklet, réception des blocs PCM
- `src/scribe.rs` : WebSocket `wss://api.elevenlabs.io/v1/speech-to-text/realtime?model_id=scribe_v3_live&token=…`, envoi de messages `input_audio_chunk` (audio en base64), lecture de `session_started`, `partial_transcript` et `committed_transcript`
- `src/ui.rs` : boutons Démarrer/Arrêter, une ligne grise pour le partiel, une liste pour les phrases validées, et l'état de la connexion

## Ordre de construction, et ce que tu vois à chaque étape
1. **Squelette Trunk + Leptos** (`Cargo.toml`, `index.html`, `main.rs`, `ui.rs` vide). `trunk serve` ouvre une page « VoiceMesh » avec deux boutons qui ne font rien. À casser : renomme un composant, regarde l'erreur du compilateur.
2. **Clé API** (`settings.rs`). Tu colles ta clé, tu recharges la page, elle est toujours là. À casser : vide le localStorage dans les outils du navigateur.
3. **Jeton à usage unique** (`token.rs`). Le bouton « Tester la clé » affiche `sutkn_…` tronqué. À casser : mets une fausse clé et observe l'erreur 401.
4. **Micro seul** (`pcm-worklet.js`, `mic.rs`). Le navigateur demande l'accès au micro, et un vumètre (ou un compteur de blocs) bouge quand tu parles. À casser : refuse la permission, ou change la fréquence d'échantillonnage.
5. **Connexion Scribe sans audio** (`scribe.rs`). Démarrer affiche « connecté » et le `session_id` reçu dans `session_started`. À casser : réutilise un jeton déjà consommé, la connexion est refusée.
6. **Flux audio et transcription** (`mic.rs` relié à `scribe.rs`). Tu parles en français : le texte partiel s'écrit en gris et se corrige en direct, puis passe en noir dans la liste à chaque phrase validée. À casser : coupe le Wi-Fi en pleine phrase, ou envoie de l'audio à 48 kHz sans le convertir.
7. **Arrêt propre et premier chrono**. Arrêter ferme le micro et la socket, et l'écran affiche le délai entre la fin de ta phrase et l'arrivée du texte validé. Ce chiffre devient la base du protocole de latence.

## À vérifier dans la doc au moment de coder
- Le nom exact du paramètre qui active la validation automatique par détection de parole (VAD) plutôt que la validation manuelle par défaut, ainsi que le format audio attendu (PCM 16 kHz présumé)
- Les champs exacts du message `input_audio_chunk`

Sources : [jeton à usage unique](https://elevenlabs.io/docs/api-reference/tokens/create), [API Realtime](https://elevenlabs.io/docs/api-reference/speech-to-text/v-1-speech-to-text-realtime), [événements](https://elevenlabs.io/docs/eleven-api/guides/how-to/speech-to-text/realtime/event-reference)
