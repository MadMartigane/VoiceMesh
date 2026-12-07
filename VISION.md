# VoiceMesh : vision long terme

**Ceci est un premier jet, un brouillon.** L'objectif est d'itérer sur ce texte pour l'améliorer petit à petit. Rien de ce qui suit n'est tranché, hormis les idées déjà exprimées par Mad et rappelées ici.

Statut : brouillon, pour discussion.
Source : appel vocal du 7 décembre 2026 (heure de Paris).
Ce document est la source de vérité de la vision long terme. Le brief fonctionnel du POC reste [`BRIEF.md`](BRIEF.md).

## Intention

Découpler le module vocal du harnais de l'agent. VoiceMesh deviendrait un module autonome, composé de deux parties : un front-end et un back-end.

## Les deux composants

### Front-end

- Il gère la capture et la lecture audio, indépendamment du protocole utilisé plus loin.
- Smart Turn y décide quand le tour de parole est fini (silence et prosodie, sans comprendre le contenu).
- Il ne communique qu'avec le back-end : il n'échange pas directement avec le harnais.

### Back-end

- C'est le seul interlocuteur du front-end.
- C'est un passe-plat : il ne prend aucune décision et transmet chaque tour au harnais.
- Il interagit avec le harnais (le « gros moteur ») via le protocole ACP (Agent Client Protocol). Voir la spécification : [https://agentclientprotocol.com/protocol/overview](https://agentclientprotocol.com/protocol/overview).
- Le détail de ce dialogue (session, permissions, forme d'un tour transmis) n'est pas encore tranché.

## Latence audio

La latence audio doit être validée par des tests. Les budgets de latence (seuils acceptables) et la méthode de mesure ne sont pas encore définis.

## Rapport à l'état actuel

Aujourd'hui, VoiceMesh est un POC entièrement dans le navigateur (Rust compilé en WebAssembly, Leptos, Trunk). La boucle de conversation (micro, STT, détection de fin de tour, LLM, TTS) vit dans la page. Les fournisseurs de STT, TTS et LLM passent par des connecteurs interchangeables. Le LLM du POC ne déclenche aucune action : c'est un interlocuteur, pas un agent. Le jalon 2 et le choix de fournisseur, de modèle et de voix sont sur `develop`.

Cette vision ajoute un back-end découplé et un lien avec un harnais via ACP. Comment ce back-end coexiste avec le POC actuel, qui vit tout entier dans le navigateur, reste une question ouverte : où il tourne, s'il remplace ou complète l'application navigateur, ce qui reste dans le navigateur.

## Questions ouvertes

- Comment le back-end coexiste-t-il avec le POC actuel, entièrement dans le navigateur (où il tourne, s'il remplace ou complète l'application navigateur, ce qui reste dans le navigateur) ?
- Où s'exécute le back-end ? Quelles contraintes de ressources ?
- Quels budgets de latence audio, et quelle méthode de mesure pour les tests ?
- Quelle version et quel usage d'ACP entre le back-end et le harnais (session, permissions, forme d'un tour transmis) ?
- Sous quelle forme le back-end transmet-il chaque tour au harnais ?
- Comment le front-end et le back-end communiquent-ils (protocole, transport) ? Le front-end ne parle qu'au back-end, mais le canal n'est pas choisi.
- Comment cette architecture succède-t-elle au POC actuel (connecteurs, boucle navigateur) sans tout casser d'un coup ?
