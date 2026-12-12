# VoiceMesh : vision long terme

**Ceci est un premier jet, un brouillon.** L'objectif est d'itérer sur ce texte pour l'améliorer petit à petit. Rien de ce qui suit n'est tranché, hormis les idées déjà exprimées par Mad et rappelées ici.

Statut : brouillon, pour discussion.
Source : appel vocal du 7 décembre 2026 (heure de Paris).
Ce document est la source de vérité de la vision long terme. Le brief fonctionnel du POC reste [`BRIEF.md`](BRIEF.md).

## Intention

Découpler le module vocal du harnais de l'agent. VoiceMesh deviendrait un module autonome, composé de deux parties : un front-end et un back-end.

## Les deux composants

Chaîne retenue : navigateur → back-end (API VoiceMesh) → services extérieurs (dont Scribe pour la transcription et ElevenLabs pour la voix) et harnais (ACP). Seul le back-end parle à l'extérieur, sans aucune exception.

### Front-end

- Il tourne dans le navigateur et gère la capture et la lecture audio.
- Smart Turn y décide quand le tour de parole est fini (silence et prosodie, sans comprendre le contenu).
- La transcription (STT) et la voix (TTS) ne sont plus appelées depuis le navigateur : le front-end envoie l'audio capté au back-end et joue l'audio qu'il en reçoit.
- Il ne communique qu'avec le back-end, par l'API VoiceMesh. Il ne parle pas ACP et n'échange jamais directement avec le harnais.

### Back-end

- C'est l'app Rust elle-même. Elle tourne en local, sur la machine du harnais, sert la page du front-end et expose l'API VoiceMesh.
- C'est le seul interlocuteur du front-end, et le seul composant qui parle à l'extérieur, sans exception : services de transcription (Scribe) et de voix (ElevenLabs), harnais compris. Raison donnée par Mad : éviter les problèmes de CORS (ElevenLabs les accepte aujourd'hui, une future API pourrait ne pas le faire).
- C'est un passe-plat : il ne décide pas du contenu des tours et transmet chaque tour au harnais. Cela ne préjuge pas de la gestion du dialogue ACP (session, permissions), qui reste à trancher.
- Il parle au harnais (le « gros moteur ») via ACP (Agent Client Protocol), avec la crate Rust officielle [`agent-client-protocol`](https://crates.io/crates/agent-client-protocol). Voir la [spécification](https://agentclientprotocol.com/protocol/overview). Le transport standard d'ACP est stdio : le back-end lance le harnais comme sous-processus, d'où la même machine.
- Le détail de ce dialogue (session, permissions, forme d'un tour transmis) n'est pas encore tranché.

## Protocole entre le front-end et le back-end

Décisions de Mad du 2026-12-07 :

- Le back-end fait passe-plat entre le front-end et chaque fournisseur : il réutilise les formes d'échange des fournisseurs, endpoint par endpoint, sans protocole VoiceMesh inventé.
- Le transport retenu est le WebSocket (pas de WebRTC).
- Le LLM ne change pas pour l'instant : l'appel passe seulement du front-end au back-end, au même format, en attendant le passage au harnais.
- La règle d'AGENTS.md « le protocole navigateur-proxy suit la forme de l'API ElevenLabs » est à revoir, puisque l'API VoiceMesh est désormais le produit et non plus un proxy de développement. Sa nouvelle formulation reste à décider.
- Encore ouvert : l'audio du relais Scribe entre navigateur et back-end, en JSON avec base64 ou en cadres binaires. Point de départ existant : aujourd'hui, la page envoie déjà l'audio à Scribe en messages JSON `input_audio_chunk` avec l'audio PCM en base64 (`src/scribe.rs`) ; le worklet PCM (`pcm-worklet.js`) ne poste des blocs float qu'au thread principal du navigateur, il ne parle pas au réseau.

## Latence audio

La latence audio doit être validée par des tests. Les budgets de latence (seuils acceptables) et la méthode de mesure ne sont pas encore définis.

## Rapport à l'état actuel

Aujourd'hui, VoiceMesh est un POC entièrement dans le navigateur (Rust compilé en WebAssembly, Leptos, Trunk). La boucle de conversation (micro, STT, détection de fin de tour, LLM, TTS) vit dans la page. Les fournisseurs de STT, TTS et LLM passent par des connecteurs interchangeables. Le LLM du POC ne déclenche aucune action : c'est un interlocuteur, pas un agent. Le jalon 2 et le choix de fournisseur, de modèle et de voix sont sur `develop`.

Cette vision ajoute le back-end : l'app Rust locale qui sert la page, expose l'API VoiceMesh, relaie chaque tour au harnais via ACP à la place de l'appel direct du navigateur au LLM, et porte aussi les appels à Scribe et à ElevenLabs que le navigateur fait aujourd'hui directement.

## Questions ouvertes

- Quels budgets de latence audio, et quelle méthode de mesure pour les tests ?
- Quel usage d'ACP entre le back-end et le harnais (session, permissions, forme d'un tour transmis) ?
- Comment cette architecture succède-t-elle au POC actuel (connecteurs, boucle navigateur) sans tout casser d'un coup ?
