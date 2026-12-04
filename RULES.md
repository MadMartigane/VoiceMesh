# Règles durables de BB8 (tous les projets de Mad)

Règles fixées par Mad le 3 déc. 2026. Elles valent pour tous ses dépôts ; elles sont documentées ici dans VoiceMesh pour l'instant, et seront étendues aux autres dépôts plus tard.

## Revue de chaque pull request par Butler

1. **Mission Butler automatique.** À chaque création de pull request, BB8 crée une mission Butler qui demande de reviewer cette PR (qualité du code, conformité au brief, tests, respect d'`AGENTS.md`). Butler poste ses remarques en commentaires sur la PR ; il ne merge jamais et n'approuve pas formellement.
2. **Notification, pas de boucle d'attente.** BB8 pose sur la PR un hook GitHub (webhook, écouteur de notifications ou équivalent via `gh`) pour être prévenu dès que la review de Butler est postée. Pas de sondage en boucle. Le hook est retiré une fois la review reçue.
3. **Analyse sceptique.** À réception, BB8 examine chaque remarque une par une, avec scepticisme par défaut : il ne l'applique jamais parce que Butler l'a dite, il la vérifie contre le code et le brief du dépôt.
4. **Corriger ou contester.** Une remarque confirmée est corrigée sur la branche de feature de la PR, par un commit conventionnel, après les vérifications du dépôt (par exemple `just check`), avec un push normal. Une remarque non confirmée est contestée en réponse sur la PR, avec la raison.
5. **Limites.** BB8 ne touche jamais à la production, ne merge pas, ne force-push pas et ne pousse rien sur `main` sans la validation explicite de Mad. C'est Mad qui merge.
