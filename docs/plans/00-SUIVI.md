# Suivi des plans (mis à jour le 2026-12-25)

**À lire en premier.** Ce dossier ne contient que les plans encore actifs. Tout le reste est terminé et rangé dans [`termines/`](termines/) : ne pas l'exécuter.

## Où on en est

Version publiée : **0.3.14** (25/12). Tous les plans essentiels sont codés et publiés.

### Plans actifs

| Plan | État | Prochaine étape |
|---|---|---|
| [8 — Vitesse](08-VITESSE-ET-QUOTA.md) | Mesure en place depuis la 0.3.10 | **À partir du 31/12** : analyser les mesures (partie H), puis décider quoi accélérer |
| [12 — Weaver complet](12-WEAVER-COMPLET.md) | En pause, finition facultative | Seulement sur demande |
| [14 — Gestes, insertion et reprise](14-GESTES-INSERTION-REPRISE.md) | En pause, peu d'utilité mesurée | Seulement sur demande ; plan à réécrire avant de coder |

### Essais réels encore à faire

Un défaut trouvé se corrige à part, sans rouvrir le plan.

- **VS Code :** dicter « ouvre le fichier » suivi d'un nom de fichier du projet (plan 10).
- **Outlook, Teams, Slack :** une dictée en réponse à un message (plan 9), puis Weaver (plan 11).
- **Micro changé en pleine dictée :** l'alerte reste, et la fin affiche « Le micro ne répond plus » (plan 13).

### Idées ouvertes, à ne lancer que sur demande

- Réduire les plafonds de Weaver pour les fournisseurs limités (Groq), avant une vente.
- Extension Chrome pour lire un document entier.
- Mesurer le validateur et le juge sur Claude Haiku 5.5 et Sonnet 5.5 (plan 17, coût d'API).
- Mesure B du style appris, `bench-style/observe.py`, hors dépôt (plan 5).
- Comparer l'ordre des noms envoyés au modèle (plan 4, N6).
- Échap pour annuler un Polish ou une transformation trop lente.

### Plans terminés

Le détail de chacun (ce qui a été fait, tests, décisions) est dans [`termines/SUIVI-DETAILLE.md`](termines/SUIVI-DETAILLE.md).

| Plan | Release |
|---|---|
| [0 — Corrections de bugs](termines/00-CORRECTIONS-BUGS.md) | 0.3.0 |
| [1 — Transcription propre](termines/01-TRANSCRIPTION-PROPRE.md) | 0.3.0 |
| [2 — Capture dès l'appui et icône](termines/02-CAPTURE-ET-ICONE.md) | 0.3.1 |
| [3 — Suivi des corrections](termines/03-SUIVI-DES-CORRECTIONS.md) | 0.3.2, 0.3.3 |
| [16 — Architecture modulaire](termines/16-ARCHITECTURE-MODULAIRE.md) | 0.3.3 |
| [4 — Mots et dictionnaire](termines/04-MOTS-ET-DICTIONNAIRE.md) | 0.3.4, 0.3.5 |
| [5 — Style appris](termines/05-STYLE-APPRIS.md) | 0.3.6, 0.3.7 |
| [6 — Préférences écrites](termines/06-PREFERENCES.md) | 0.3.8 |
| [17 — Capacités des fournisseurs](termines/17-CAPACITES-FOURNISSEURS.md) | 0.3.9 |
| [9 — Lecture des conversations](termines/09-LECTURE-DES-CONVERSATIONS.md) | 0.3.11 |
| [10 — Contexte de développement](termines/10-CONTEXTE-DE-DEVELOPPEMENT.md) | 0.3.11 |
| [11 — Weaver, l'essentiel](termines/11-WEAVER-ESSENTIEL.md) | 0.3.11, 0.3.12 |
| [13 — Alerte « Micro muet »](termines/13-AUDIO-ET-MICRO.md) | 0.3.13 |
| [15 — Statistiques, recherche, bon écran](termines/15-CONFORT.md) | 0.3.14 |

Plan 7 (retouche vocale) : abandonné le 04/12, fichier supprimé. La liste d'origine et ses idées numérotées : [`termines/00-LISTE-DES-PLANS.md`](termines/00-LISTE-DES-PLANS.md).

## Règles pour tous les plans (à lire avant de coder)

1. **Aucune régression.** Chaque plan améliore sans rien dégrader. Avant de changer un comportement de dictée, de contexte ou d'apprentissage :
   - les tests existants restent verts ;
   - un test fige le comportement actuel s'il n'y en a pas ;
   - on compare avant et après sur des cas réels (historique, labo de prompt) ;
   - en cas de doute, l'ancien comportement reste.
2. **Utilité d'abord.** Avant d'exécuter un plan, vérifier dans le journal et l'historique que le besoin existe, et l'adapter au code actuel. Un cas rare et coûteux est noté, pas codé.
3. **Méthode.** Superpowers (test avant code, vérifier avant d'affirmer), Ponytail (le plus petit changement complet), Impeccable pour toute interface.
4. **Revue indépendante** du plan, puis de chaque lot, lancée en parallèle. Le relecteur reçoit le contexte et ces règles, et ne modifie aucun fichier. Jamais les données personnelles de `Desktop\Handy Flow\Data`.
5. **Tests lourds l'un après l'autre** (suite Rust, tests d'écran, compilation). Aucun test qui prend le clavier, le focus, le micro ou le presse-papiers.

## Quand un plan est terminé

Publié et essayé : déplacer son fichier dans `termines/`, le passer dans le tableau ci-dessus, et garder ici seulement ce qui reste à faire.
