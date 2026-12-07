# VoiceMesh : vision long terme

**Ceci est un premier jet, un brouillon.** L'objectif est d'itérer sur ce texte pour l'améliorer petit à petit. Rien de ce qui suit n'est tranché, hormis les idées déjà exprimées par Mad et rappelées ici.

Statut : brouillon, pour discussion.
Source : appel vocal du 7 décembre 2026 (heure de Paris).
Ce document ne remplace ni le brief fonctionnel du POC ([`BRIEF.md`](BRIEF.md)), ni le principe d'architecture actuelle ([`AGENTS.md`](AGENTS.md), section « Target architecture »).

## Intention

Découpler le module vocal du harnais de l'agent. VoiceMesh deviendrait un module autonome, composé de deux parties : un front-end et un back-end.

## Les deux composants

### Front-end

- Il gère la capture et la lecture audio, indépendamment du protocole utilisé plus loin.
- Il ne communique qu'avec le back-end : il n'échange pas directement avec le harnais.

### Back-end

- C'est le seul interlocuteur du front-end.
- Il interagit avec le harnais (le « gros moteur ») via le protocole ACP (Agent Client Protocol). Voir la spécification : [https://agentclientprotocol.com/protocol/overview](https://agentclientprotocol.com/protocol/overview).
- Le détail de ce dialogue (session, permissions, forme d'une mission) n'est pas encore tranché.

## Routeur de décision

Un modèle léger et rapide tient la conversation et décide *quand* transmettre une mission au harnais. Le harnais n'est pas sollicité à chaque tour : seulement lorsqu'un vrai travail d'agent est nécessaire.

Cette idée rejoint, sans la trancher, la couche hybride déjà esquissée dans [`BRIEF.md`](BRIEF.md) (mise de côté pour le POC) : une couche conversationnelle qui ne délègue au modèle plus lourd que les morceaux qui demandent un vrai travail.

Où tourne ce modèle léger, quel modèle est retenu, et ce qu'est concrètement une « mission » restent des questions ouvertes.

## Latence audio

La latence audio doit être validée par des tests. Les budgets de latence (seuils acceptables) et la méthode de mesure ne sont pas encore définis.

## Rapport à l'état actuel

Aujourd'hui, VoiceMesh est un POC entièrement dans le navigateur (Rust compilé en WebAssembly, Leptos, Trunk). La boucle de conversation (micro, STT, détection de fin de tour, LLM, TTS) vit dans la page. Les fournisseurs de STT, TTS et LLM passent par des connecteurs interchangeables. Le LLM du POC ne déclenche aucune action : c'est un interlocuteur, pas un agent. Le jalon 2 et le choix de fournisseur, de modèle et de voix sont sur `develop`.

Le principe « Target architecture » d'[`AGENTS.md`](AGENTS.md) (posé par Mad le 4 décembre 2026) vise une application qui vit toute entière dans le navigateur, sans processus serveur local. Les seules exceptions sont les appels sortants vers des API externes (LLM, TTS, STT). Le proxy de développement n'en fait pas partie.

La présente vision introduit un composant back-end, et un lien avec un harnais via ACP. Cela s'écarte du principe « tout dans le navigateur, pas de serveur local ». **Ce n'est pas une décision : c'est une question ouverte.** Il faudra dire comment ce back-end s'articule avec le principe actuel (où il tourne, s'il remplace ou complète l'application navigateur, ce qui reste dans le navigateur).

## Questions ouvertes

- Comment le back-end s'articule-t-il avec le principe « Target architecture » (application entièrement dans le navigateur, pas de serveur local) ?
- Où s'exécutent le back-end et le modèle routeur ? Quel modèle, quelles contraintes de ressources ?
- Quels budgets de latence audio, et quelle méthode de mesure pour les tests ?
- Quelle version et quel usage d'ACP entre le back-end et le harnais (session, permissions, forme d'une mission) ?
- Qu'est-ce qu'une « mission » remise au harnais, et qui la formule ?
- Comment le front-end et le back-end communiquent-ils (protocole, transport) ? Le front-end ne parle qu'au back-end, mais le canal n'est pas choisi.
- Comment cette architecture succède-t-elle au POC actuel (connecteurs, boucle navigateur) sans tout casser d'un coup ?
