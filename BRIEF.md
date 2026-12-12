# VoiceMesh : brief du POC (document de réflexion)

Statut : discussion et recherche uniquement, aucune implémentation (cadre posé par Mad le 3 déc. 2026).
Pas encore de repo GitHub : ce brief vit dans les notes de BB8 en attendant la création du repo.
Source : appel vocal du 3 déc. 2026 (8 h 35 – 9 h 00, heure de Paris) et recherches associées.

## Intention

Cette section décrit l'intention du POC. La vision long terme est dans [`VISION.md`](VISION.md).
- Retrouver avec Butler (et d'autres agents) une interaction vocale aussi fluide qu'un appel.
- Cap : l'expérience utilisateur optimale ; on recule seulement là où le coût ou le matériel bloque.
- Une chaîne naïve ASR → LLM → TTS à chaque tour est jugée trop lente.

## Architecture visée (hybride, mise de côté pour le POC : tout part directement au LLM, voir Décisions actées)

Cette section décrit l'architecture visée du POC. La vision long terme est dans [`VISION.md`](VISION.md).
- Une couche audio conversationnelle garde la conversation vivante.
- Elle ne délègue au LLM texte que les « morceaux choisis » qui demandent un vrai travail (recherche, analyse…), en tâche de fond.
- Retour texte minimal à l'écran : retenu, car quasi gratuit (transcription affichée, réponses lues).
- Phase 2 (hors POC) : instructions inverses de type « souviens-toi », lecture dans une mémoire.

## Décisions actées

Ces décisions décrivent le POC tel qu'il a été décidé le 3 déc. 2026. Pour la vision long terme, qui prévoit notamment un back-end seul à parler à l'extérieur, voir [`VISION.md`](VISION.md).

| Sujet | Décision |
|---|---|
| Nom | VoiceMesh (validé par Mad) |
| Forme du POC | Petite application web dans le navigateur |
| Stack | Rust + WebAssembly ; outillage (clippy, rustfmt, linters) calqué sur coach-tools |
| **Structure du projet** | **Comme coach-tools : Leptos (rendu côté navigateur) construit avec Trunk ; un seul crate pour le jalon 1, sans crate cœur séparé (découpage plus tard si ça grossit) ; seul fichier JavaScript accepté : le petit module worklet de conversion PCM du micro (comme sw.js dans coach-tools)** (décision du 3 déc. 2026) |
| Repo | Nouveau repo public sous MadMartigane ; premier commit sur main, ensuite branches + PR |
| Hébergement du POC | La machine de Mad |
| LLM | Via API, pas en local |
| Couche LLM | **API compatible OpenAI + clé API**, saisie et stockée comme les autres clés via la page d'admin. **Provider et modèle volontairement non choisis à ce stade** (report décidé par Mad le 3 déc. 2026, hors phase de brief fonctionnel) |
| **Clés API (Scribe + LLM)** | **Stockées dans le navigateur, via une page d'admin intégrée à l'app WASM, chiffrées au repos ; pas de serveur Rust local pour les clés** (décision du 3 déc. 2026) |
| **Transport audio** | **Flux continu de type WebSocket entre le navigateur et Scribe, pas de WebRTC** (décision du 3 déc. 2026 ; raison : le plus simple techniquement, POC d'abord, on itérera ensuite) |
| **TTS (texte → voix)** | **ElevenLabs Eleven v4 Turbo, même clé API que Scribe** (décision du 3 déc. 2026). **Mise à jour jalon 2 : Kyutai Pocket TTS en serveur local sur la machine de Mad** (point rouvert par `JALON_2.md`, consigne de Mad du 3 déc. 2026 ; voir `DECISIONS.md`) |
| **Périmètre de l'app navigateur** | **Boucle de conversation complète dans le navigateur : capture micro, détection de parole, envoi au LLM par l'API compatible OpenAI, réception de la réponse, lecture en TTS. Le LLM ne déclenche aucune action en coulisse : pas un vrai agent, juste un interlocuteur conversationnel pour le POC** (décision du 3 déc. 2026) |
| **Fin de tour** | **Envoi automatique : détection du silence, délai de grâce d'environ 300 ms où l'on peut encore reprendre, sous-titre en direct de ce qui va partir. Barge-in : si l'utilisateur parle pendant la réponse TTS, la voix se coupe immédiatement, sans finir sa phrase** (décision du 3 déc. 2026) |
| **Critère de réussite du POC** | **Ressenti humain : la conversation paraît-elle naturelle ? Pas d'objectif chiffré de latence. Le chrono à l'écran du jalon 1 (du silence à l'arrivée du texte) suffit pour l'instant ; une mesure de bout en bout jusqu'au premier son pourra être ajoutée si le ressenti n'est pas bon** (décision du 3 déc. 2026) |
| **Principe de travail et repo** | **Mad et BB8 définissent le brief fonctionnel ensemble ; une fois le brief validé par Mad, BB8 exécute en autonomie, sans validation intermédiaire : création du repo GitHub (brief, règles de travail AGENTS.md, squelette du jalon 1), implémentation, tests, pull requests selon l'AGENTS.md. Mad relit uniquement au stade des PR. Face à un point bloquant non tranché, BB8 lance un sous-agent avec tout le contexte et lui demande de trancher (décision consignée dans DECISIONS.md). C'est un POC, donc pas de vrai risque : les erreurs sont permises et attendues. Toujours sans merge, déploiement ni force-push par BB8** (décision du 3 déc. 2026) |
| **Couche de passage de main** | **Retirée du POC : pas de petit modèle rapide ni de délégation par mots-clés, tout part directement au LLM. Raison : simplifier le POC ; l'idée de réponse immédiate plus travail de fond est mise de côté pour l'instant** (décision du 3 déc. 2026) |
| Langue | Français d'abord |
| **ASR (audio → texte)** | **ElevenLabs Scribe v3 Live** (décision du 3 déc. 2026, voir ci-dessous) |

### Mots-clés de délégation (première liste, hors POC depuis le 3 déc. 2026)
Vers le LLM : vérifie, trouve, compare, recherche, analyse, résume, calcule, planifie, génère, explique.
Restent côté audio : c'est quoi, dis-moi, raconte.

## Décision clés API (3 déc. 2026)

Cette décision décrit le POC. La vision long terme, où seul le back-end parle à l'extérieur et porte donc les clés et les appels à Scribe et au LLM, est dans [`VISION.md`](VISION.md).
- Les clés ElevenLabs Scribe et LLM sont saisies dans une page d'admin de l'app WASM et stockées localement dans le navigateur, chiffrées au repos.
- ~~Mini serveur Rust local qui garde les clés et relaie les flux~~ : recommandation abandonnée.
- Raison (Mad) : c'est un POC, un accès physique à l'appareil casse déjà la sécurité, le durcissement viendra plus tard.
- Connexion à Scribe depuis le navigateur : ouvrir le WebSocket `wss://api.elevenlabs.io/v1/speech-to-text/realtime?model_id=scribe_v3_live` avec un jeton à usage unique dans le paramètre `token` de l'URL, pas la clé API en en-tête `xi-api-key`. C'est ce que recommande la doc ElevenLabs pour une session ouverte côté client ([doc](https://elevenlabs.io/docs/api-reference/speech-to-text/v-1-speech-to-text-realtime)). Raison : un navigateur ne peut pas ajouter d'en-têtes à un WebSocket, et le jeton jetable évite de faire circuler la clé longue durée dans chaque connexion.
- Limite assumée pour le POC : le jeton s'obtient auprès de l'endpoint de jetons à usage unique, qui demande la clé API. La clé reste donc stockée et utilisée dans le navigateur.
- Conséquence : l'app reste 100 % WASM côté client, comme coach-tools ; le navigateur appelle directement Scribe et le LLM.

## Décision TTS (3 déc. 2026)
> Mise à jour jalon 2 (3 déc. 2026) : `JALON_2.md` a rouvert ce choix ; le jalon 2 lit les réponses avec **Kyutai Pocket TTS** (`pocket-tts serve`, modèle français, voix du catalogue), en local sur la machine de Mad. Le texte ci-dessous reste comme trace de la décision initiale.

Choix pour le POC : **ElevenLabs Eleven v4 Turbo**, avec la même clé API que Scribe v3 Live ([tarifs](https://elevenlabs.io/pricing/api), [modèles](https://elevenlabs.io/docs/overview/models)).
- Prix : 0,04 $ les 1 000 caractères, soit environ 0,04 $ par minute de voix.
- Latence : environ 100 ms en médiane (chiffre éditeur).
- Streaming : oui, notamment par WebSocket.
- Français : la doc annonce 90+ langues ; la présence du français dans la liste détaillée reste à confirmer.

Alternatives notées, non retenues :
- Flash v2.5 : même prix, 75–100 ms annoncés, 32 langues.
- v3 Conversational : 0,04 $, 165–280 ms annoncés (les deux chiffres figurent sur les pages ElevenLabs).
- Eleven v4 (expressif) : 0,08 $ les 1 000 caractères.
- Realtime v1, parole-à-parole tout-en-un : 0,08 $/min plus les tokens LLM, 570–620 ms avant le premier son ; écarté pour la latence.

## Décision ASR (3 déc. 2026)
Choix pour le POC : **ElevenLabs Scribe v3 Live** (cloud, streaming).
- Prix : environ 0,22 $/h d'audio en live (0,20 $/h en batch), offre gratuite 4,5 h batch + 2,5 h live ([tarifs](https://elevenlabs.io/pricing/api)).
- Qualité FR : meilleur WER relevé, 2,6 % sur FLEURS fr selon un banc indépendant ([TypeWhisper](https://typewhisper.github.io/typewhisper-benchmark/?suite=clean-speech-fleurs-fr&view=suite)) ; FLEURS = parole lue, pas une conversation bruitée.
- Latence : le chiffre d'environ 150 ms annoncé concerne Scribe v2, pas v3 ; latence v3 à mesurer dans le POC.
- Confidentialité : opt-out de l'entraînement ; rétention zéro et résidence UE réservées à l'offre Entreprise.
- Remplace la recommandation précédente (Mistral Voxtral Mini Transcribe Realtime 3, 0,48 $/h, 2,9 % FLEURS chiffre éditeur), qui n'est plus le premier choix.

Solutions de repli :
1. **Soniox `stt-rt-v6`** (cloud) : environ 0,12 $/h en streaming, français supporté, pas d'entraînement ni de rétention, région UE activable ; pas de WER FR publié ([tarifs](https://soniox.com/pricing)).
2. **Parakeet TDT 0.6B v3 en local** : 0 $, l'audio ne quitte pas la machine, WER FLEURS fr 5,0–5,15 % (9,3 % en int8 sherpa-onnx), environ 20× le temps réel sur M2 Pro ([modèle](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3)).

Écartés pour un agent live : OVHcloud Whisper (batch seulement), Whisper navigateur tiny/base (qualité FR trop basse).

## Points encore ouverts
Reporté volontairement (pas une question ouverte de cette phase) : provider et modèle LLM.

Aucun point ouvert au 3 déc. 2026 : le brief est prêt pour validation par Mad.

## Historique
- 2026-12-03 : jalon 2 : boucle micro → Scribe → LLM → TTS en place ; fin de tour et barge-in par un VAD local (Silero) et Pipecat Smart Turn v3 dans le WASM, VAD de Scribe en repli ; TTS passé à Kyutai Pocket TTS en local ; endpoints et clés dans un fichier de config local non versionné.
- 2026-12-03 : structure du projet fixée (Leptos + Trunk, un seul crate pour le jalon 1, seul JS : worklet PCM) ; dernier point ouvert fermé.
- 2026-12-03 : couche de passage de main retirée du POC, tout part directement au LLM (simplification) ; point retiré des questions ouvertes.
- 2026-12-03 : principe d'autonomie complété : point bloquant tranché par un sous-agent avec tout le contexte ; erreurs permises et attendues (POC).
- 2026-12-03 : principe d'autonomie fixé : à la validation du brief, BB8 crée le repo (brief, règles, squelette du jalon 1), implémente, teste et ouvre les PR sans attendre ; Mad relit aux PR ; point « création du repo » retiré des questions ouvertes.
- 2026-12-03 : critère de réussite fixé au ressenti (conversation naturelle), sans objectif chiffré ; chrono du jalon 1 suffisant, mesure jusqu'au premier son plus tard si besoin ; point retiré des questions ouvertes.
- 2026-12-03 : fin de tour fixée : délai de grâce ~300 ms avec sous-titre en direct, et coupure immédiate de la voix si l'utilisateur reparle (barge-in) ; point retiré des questions ouvertes.
- 2026-12-03 : périmètre de l'app navigateur fixé : boucle de conversation complète (micro, détection de parole, LLM, TTS), sans action d'agent ; point retiré des questions ouvertes.
- 2026-12-03 : couche LLM fixée sur une API compatible OpenAI + clé via la page d'admin ; provider et modèle reportés ; question retirée des points ouverts.
- 2026-12-03 : TTS fixé sur ElevenLabs Eleven v4 Turbo (même clé que Scribe) ; point retiré des questions ouvertes.
- 2026-12-03 : connexion à Scribe depuis le navigateur par jeton à usage unique dans l'URL, pas de clé API en en-tête.
- 2026-12-03 : transport audio fixé sur un flux continu de type WebSocket (pas de WebRTC) ; point retiré des questions ouvertes.
- 2026-12-03 : clés API stockées dans le navigateur (page d'admin WASM, chiffrées au repos) ; plus de serveur Rust local pour les clés.
- 2026-12-03 : liste des points ouverts détaillée (9 points).
- 2026-12-03 : brief créé ; ASR fixé sur ElevenLabs Scribe v3 Live (au lieu de Voxtral Realtime), Soniox et Parakeet local en repli.
