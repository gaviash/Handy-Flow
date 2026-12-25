# Plan 17 : capacités des fournisseurs en un seul endroit, puis Claude complet (2026-12-20)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (or subagent-driven-development) to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal :** une seule fonction Rust dit ce que chaque fournisseur sait faire ; le reste du code et l'interface la lisent. Ensuite, Claude (format Anthropic) sert aussi le validateur, son secours et le secours du juge.
**Architecture :** module pur `providers.rs` (aucun `AppHandle`) ; les capacités arrivent au frontend dans la réponse de `get_app_settings` ; le frontend ne recode plus aucune règle.
**Tech Stack :** Rust (Tauri 2, specta), React/TypeScript, Playwright.
**Durée :** partie A 4–5 h, partie B 2–3 h, hors compilation à froid et essais réels.
**Règle absolue :** aucune régression des dictées, du contexte, de l'apprentissage ni des réglages existants. Tout doit fonctionner après. La partie A ne change **aucun** comportement : les tests de caractérisation (A1) passent sans modification jusqu'à la fin de A.

Relu trois fois par Codex Sol (proposition, plan, relecture finale, 20/12) ; corrections intégrées.

**Exécuté le 20/12** (branche `feat/provider-capabilities`, fusionnée dans `main`, release **0.3.9**). Parties A, B et D bis faites ; chaque partie relue par Codex Sol jusqu'à « fusionnable ». 848 tests Rust (845 avant), Playwright 161 réussis + les 16 mêmes captures « visual » qu'en `main`. Écartés (règle valeur/coût) : le scénario Playwright Anthropic + Clef (la garde est `validate_choice`, testée en Rust) et `upsert_provider` dans le mock (manque antérieur). Reste B3, dernier point : la mesure réelle avec ta clé Anthropic, seulement avec ton accord. Journal des décisions : `.audit/plan17.tsv` du worktree (hors git).

**Ajustements de la relecture finale (20/12)** : `provider_caps` porte `#[serde(default, skip_serializing_if = "Vec::is_empty")]` **sans** `skip_deserializing` (specta l'omettrait des bindings) ; il n'est rempli que dans la copie renvoyée par `get_app_settings`, donc jamais écrit sur disque. `Feature::ALL` passe en `pub(crate)`. Le banc d'intégration du juge (B1, dernier point) est retiré : le format Anthropic du client est déjà testé dans `llm_client.rs` (`anthropic_format_*`), les essais, délais et secours du juge ne dépendent pas du format ; seul le choix des cibles est nouveau, et il est testé.

## A. Constat (vérifié dans le code)

Les règles « ce fournisseur peut-il servir telle fonction / faut-il une clé / peut-on le supprimer » sont recodées à 9 endroits :

| Règle                                                       | Endroits                                                                                                                                           |
| ----------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| Fonction servie (format OpenAI, pas Apple, sauf réécriture) | `features.rs:392` `compatible_provider` ; `features.rs:765` `set_api_format_in` ; `FeatureModelsCard.tsx:205-211` ; `transcriptionConfig.ts:21-23` |
| Pas de clé requise (`custom`, `custom-*`, Apple)            | `features.rs:264` `keyless` ; `ProvidersCard.tsx:47-50` ; `transcriptionConfig.ts:29-31`                                                           |
| Supprimable (`custom`, `custom-*`)                          | `features.rs:603` ; `ProvidersCard.tsx:378`                                                                                                        |
| Format modifiable (`custom` seul, pas `custom-*`)           | `features.rs:763` ; `ProvidersCard.tsx:273`                                                                                                        |
| Modèle fixe, rien à configurer (Apple)                      | `features.rs:834`, `:850` ; `ProvidersCard.tsx:176`                                                                                                |

**Hors périmètre, volontairement** (dialectes de protocole, données ou règles figées ; un seul endroit chacun) :

- `llm_client.rs:60-130` paramètres de réflexion par URL/identifiant ; `actions.rs:463` `rewrite_reasoning` ; `actions.rs:813`, `:902-909` chemin Apple et sorties structurées de la réécriture ; `judge.rs:123` `judge_schema` ; `settings.rs:1146` modèle par défaut ; `cloud_asr::PROVIDERS`.
- `ProvidersCard.tsx:246` édition d'URL : déjà pilotée par la donnée `allow_base_url_edit`.
- `features.rs:853` bouton Tester : déjà piloté par `models_endpoint`.
- `features.rs:179-195` `legacy_judge` : règle **figée** de la migration historique. Elle ne doit pas suivre les capacités, sinon ouvrir Claude changerait la migration des anciens réglages. Seulement un commentaire.
- `FeatureModelsCard.tsx:500` : disponibilité d'Apple Intelligence sur la machine (vérifiée à part), pas une capacité.

## B. Conception

| #   | Décision                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | Nouveau module `src-tauri/src/providers.rs`, pur. Par identifiant : `needs_key(id)`, `removable(id)`, `format_editable(id)`, `fixed_model(id)`. Par format et identifiant : `serves(format, id, f: Feature) -> bool` (prend les champs, pas le fournisseur, pour servir aussi au changement de format).                                                                                                                                                                                                                                                          |
| 2   | Règles recopiées **à l'identique** : `serves` = `Rewrite` → vrai ; `RewriteFallback` → pas Apple ; autres → format OpenAI et pas Apple. `needs_key` = ni `custom`, ni `custom-*`, ni Apple. `removable` = `custom` ou `custom-*`. `format_editable` = `custom` seul. `fixed_model` = Apple.                                                                                                                                                                                                                                                                      |
| 3   | `ProviderCaps { id, features: Vec<Feature>, needs_key, removable, format_editable, fixed_model }` (`Serialize`, `specta::Type`), construit par `caps(p)` pour chaque fournisseur **de la liste effective** (Apple n'y est que sur macOS ARM64, comme aujourd'hui).                                                                                                                                                                                                                                                                                               |
| 4   | `set_api_format_in` garde sa structure et **l'ordre de ses erreurs** : `UnsupportedProvider` (pas `format_editable`) → `FormatInUse` → `NoProvider`. Seul le prédicat interne `!matches!(feature, Rewrite \| RewriteFallback)` devient `!providers::serves(Anthropic, id, feature)`. Pas de `validate_choice` généralisé : il refuserait le retour à OpenAI d'un `custom` dont un modèle manque, ce qui marche aujourd'hui.                                                                                                                                      |
| 5   | **Une seule réponse** : `AppSettings` reçoit `provider_caps: Vec<ProviderCaps>` avec `#[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]`, rempli **seulement** dans `get_app_settings` (`commands/mod.rs:42`), qui renvoie déjà une vue (clés masquées). Le fichier de réglages ne le contient jamais (vide → non écrit ; jamais relu). Réglages et capacités ne peuvent pas se contredire, pas de second appel, rien à charger en plus au premier rendu ; onboarding, overlay, i18n et apparence lisent les mêmes réglages qu'avant. |
| 6   | `getTranscriptionConfig` lit `settings.provider_caps` et garde **l'ordre** `missingProvider` → `missingModel` → `missingKey`. `missingProvider` = fournisseur absent de la liste ou qui ne sert pas `TranscriptionApi` ; `missingKey` = `needs_key` et clé vide.                                                                                                                                                                                                                                                                                                 |

## C. Partie A : refactor sans changement de comportement

### Tâche A1 — un tableau de caractérisation (avant tout changement)

- [x] Dans `features.rs` (tests), un seul test-tableau sur les fonctions **qui restent** : `validate_choice` (problème renvoyé), `has_key`, `remove_custom_provider_in`, `set_api_format_in`. Fournisseurs : les défauts, un `custom-x`, un Apple construit à la main, un `custom` absent mais encore référencé par la transcription. Fonctions : `Feature::ALL`.
- [x] Cas d'ordre à figer : `custom-x` → `UnsupportedProvider` ; `custom` utilisé par la transcription → Anthropic `FormatInUse`, retour OpenAI accepté même si un modèle enregistré manque ; `custom` absent mais référencé → `FormatInUse` avant `NoProvider`.
- [x] `cargo test` : vert. Ce test n'est plus modifié pendant la partie A.

### Tâche A2 — module `providers.rs`

- [x] Créer `providers.rs` (B1 à B3), `mod providers;` dans `lib.rs`. Test : `caps` sur les mêmes fournisseurs.
- [x] `cargo test providers`.

### Tâche A3 — brancher le backend

- [x] `features.rs` : supprimer `compatible_provider` et `keyless` ; `validate_choice` → `providers::serves` ; `has_key` → `providers::needs_key`.
- [x] `remove_custom_provider_in` → `providers::removable` ; `refresh_provider_models`, `test_provider` → `providers::fixed_model`.
- [x] `set_api_format_in` (B4).
- [x] Commentaire sur `legacy_judge` : « règle figée de la migration : ne pas brancher sur providers ».
- [x] `AppSettings.provider_caps` et son remplissage dans `get_app_settings` (B5). Test : les réglages sérialisés pour le disque ne contiennent pas `provider_caps`.
- [x] `cargo test`, `cargo clippy` : verts, A1 inchangé.

### Tâche A4 — frontend

- [x] `bindings.ts` **généré par specta** (par le test ignoré `export_bindings`, pas par un lancement en debug qui réveillerait Handy Flow : même identifiant), pas écrit à la main ; le diff ne doit montrer que `ProviderCaps` et le champ `provider_caps`.
- [x] `FeatureModelsCard.tsx` : filtre = `settings.provider_caps` contient la fonction pour ce fournisseur ; supprimer `openAiOnly`.
- [x] `ProvidersCard.tsx` : `optional` → `!needs_key` ; `apple` → `fixed_model` ; sélecteur de format → `format_editable` ; bouton Supprimer → `removable`.
- [x] `transcriptionConfig.ts` (B6) ; `transcriptionConfig.test.ts` : mêmes cas, mêmes attendus, plus `provider_caps` dans la donnée d'essai.
- [x] Mocks Playwright : `tests/fixtures/tauri-mock.ts` calcule `provider_caps` à chaque `getAppSettings` (y compris après ajout ou suppression d'un fournisseur, `tauri-mock.ts:212`) ; `tests/providers.spec.ts` : vérifier chargement, refus de suppression, persistance comme avant.
- [x] `bun run lint`, `bun run build`, `bun src/lib/utils/transcriptionConfig.test.ts`, Playwright `providers` et les specs qui ouvrent la page Modèles, `bun run check:translations` (aucune chaîne nouvelle).
- [x] Prettier et `cargo fmt` sur les seuls fichiers touchés.

### Tâche A5 — revue

- [x] Revue Codex du diff (Sol, high, fast) : équivalence de chaque ancienne règle, ordre des erreurs, premier rendu, onboarding.

## D. Partie B : Claude complet (après A, commit séparé)

| #   | Décision                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | `serves` : `LearningValidator`, `ValidatorFallback`, `JudgeFallback` → pas Apple (format Anthropic accepté). Transcription inchangée : Anthropic n'a pas d'API vocale. La règle porte sur le format, pas sur l'identifiant `anthropic` (pas de nouveau cas spécial) ; passer un `custom` au format Anthropic reste un choix explicite de l'utilisateur.                                                                                                                                                                                        |
| 2   | **B n'ajoute aucun envoi implicite.** `providers::implicit_ok(format, id)` = la règle actuelle (OpenAI, pas Apple), utilisée par : `resolve` quand le validateur est automatique (`features.rs:451`) et la copie automatique vers le secours du validateur au choix de Clef (`features.rs:546`).                                                                                                                                                                                                                                               |
| 3   | **Existant, inchangé :** avec Clef et sans secours utilisable, le juge écrit avec le modèle de réécriture (`chat_target`, `features.rs:489`), qui peut déjà être Claude aujourd'hui. Le bloquer casserait le juge de ces utilisateurs : on le garde, et la carte du juge (`FeatureModelsCard.tsx:354`) l'affiche déjà.                                                                                                                                                                                                                         |
| 4   | Modèle `decision` (Clef, endpoint Cloudflare) sur un fournisseur au format Anthropic → `NotChatModel` dans `validate_choice` (c'est la garde, même si le catalogue marque `decision` tout seul, `features.rs:146`, `:670`). Capacité `decision_models` (= format OpenAI). `ProvidersCard` : case « Décision » masquée sauf si déjà cochée (pour pouvoir la décocher) ; `FeatureModelsCard` ne propose pas un tel modèle. `set_api_format_in` : en plus de B4, `FormatInUse` si le validateur utilise ce fournisseur avec un modèle `decision`. |
| 5   | Le juge et le validateur passent déjà au format Anthropic par `send_chat_completion_with_schema` (`llm_client.rs:552`) ; le schéma y est ignoré, le JSON est lu dans le texte (`judge.rs:296`). Aucun changement de `llm_client`.                                                                                                                                                                                                                                                                                                              |

### Tâche B1 — tests d'abord

- [x] Anthropic accepté pour validateur, secours du validateur, secours du juge ; refusé pour les deux fonctions de transcription.
- [x] Réécriture Anthropic + validateur non choisi → `UnsupportedProvider` (lexique local, comme aujourd'hui).
- [x] Réécriture Anthropic + choix de Clef → le secours du validateur **n'est pas** rempli avec Claude ; le juge garde son repli actuel (D3).
- [x] Modèle `decision` sur un fournisseur Anthropic → `NotChatModel` ; `custom` avec validateur `decision` → passage au format Anthropic refusé.
- [x] Cibles réellement appelées : validateur choisi Claude → `validator_target` ; secours du juge Claude → `secours_target`, réflexion `Off`.
- [x] ~~Banc d'intégration du juge~~ : retiré à la relecture finale (voir en tête du plan).
- [x] `judge.rs:439` : le test existant reste vert ; corriger son commentaire périmé.

### Tâche B2 — code

- [x] `providers.rs` (D1, D2, D4), `features.rs` (`resolve`, `set_feature_model_in`, `validate_choice`, `set_api_format_in`).
- [x] `bindings.ts` régénéré par specta (`decision_models`).
- [x] `ProvidersCard.tsx`, `FeatureModelsCard.tsx` (D4) ; mocks Playwright.
- [x] `cargo test`, `cargo clippy`, `bun run lint`, `bun run build`, Playwright, formatage des fichiers touchés.

### Tâche B3 — vérification

- [x] Revue Codex du diff.
- [x] Un seul build en fin de partie B, puis remplacement de `Desktop\Handy Flow` (`Data\` intact).
- [ ] **Avec ton accord seulement (coût API)** : avec ta clé, mesurer **le juge avec son propre prompt** et le validateur sur `claude-haiku-5-5` puis `claude-sonnet-5-5`. Le juge force `Off` : 15 s par tentative (45 s pour un validateur avec réflexion), et ces modèles réfléchissent par défaut sous un plafond de 4 096 jetons. Ne recommander un modèle que si ses réponses arrivent nettement sous 15 s, sans troncature.

## D bis. Tâche finale — mettre à jour les autres plans (après A et B)

Demandée par toi le 20/12. Plusieurs plans sont déjà exécutés (dont le 8) : on ne touche qu'aux plans **pas encore exécutés**.

- [x] Établir l'état réel au moment de l'exécution : `SUIVI-DETAILLE.md`, `00-LISTE-DES-PLANS.md` et `git log --all`. Ne pas se fier à l'état ci-dessous : le suivi peut être en retard.
- [x] Chercher dans chaque plan non exécuté les références devenues fausses : `compatible_provider`, `keyless`, `openAiOnly`, la signature de `getTranscriptionConfig`, les tests par identifiant (`"custom"`, `custom-`, `apple_intelligence`, `api_format`) et toute règle « ce fournisseur sert / ne sert pas telle fonction ».
- [x] Corriger **seulement** ces références : `providers::serves` / `needs_key` / `removable` / `format_editable` / `fixed_model` / `implicit_ok` / `decision_models`, et `settings.provider_caps` côté frontend.
- [x] Ne pas modifier les plans exécutés : ce sont des archives.
- [x] `AGENTS.md` (Backend Structure) : ajouter `providers.rs` et sa règle (toute nouvelle capacité de fournisseur s'y déclare, jamais dans un composant).
- [x] Prettier sur les seuls fichiers touchés (d'autres sessions éditent `docs/plans`).
- [x] **Consigner** dans la section G : date, plans lus avec leur état, plans modifiés et ce qui a changé (ou « aucune référence »).

État au 20/12, à la rédaction : seul le plan 4 (exécuté) cite `ProvidersCard` et `FeatureModelsCard` ; aucun plan de 9 à 15 ne cite les fonctions touchées.

## E. Acceptation

| Cas                                       | Attendu                                                                                                                                                                                                |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Fin de la partie A                        | test A1 inchangé et vert ; mêmes fournisseurs proposés pour chaque fonction ; mêmes messages et même ordre d'erreurs ; pied de page et onboarding inchangés ; fichier de réglages sans `provider_caps` |
| Réécriture Anthropic, rien d'autre choisi | aucune requête d'apprentissage nouvelle vers Claude                                                                                                                                                    |
| Validateur réglé sur Claude               | verdicts reçus, mots appris comme avec Groq                                                                                                                                                            |
| Transcription                             | Claude jamais proposé                                                                                                                                                                                  |
| `custom` utilisé par un validateur Clef   | passage au format Anthropic refusé avec le message existant                                                                                                                                            |

## F. Écarté

- **Réflexion « Off » sur les modèles Claude récents** (effort `low`) : touche le client partagé avec la réécriture des dictées (`actions.rs:372`, `:818`). Plan à part, avec le labo prompt.
- **Pagination de la liste des modèles Anthropic** : `fetch_models` sert aussi au bouton Tester ; l'ajout manuel d'un identifiant existe déjà (`ProvidersCard.tsx:411`).
- **Renommer « Anthropic » en « Claude (Anthropic) »** : sans apport fonctionnel.
- **Commande séparée pour les capacités** : deux appels pourraient lire deux états différents ; remplacée par B5.
- **Trait `ChatBackend`** à la place du `match` sur `api_format` : deux protocoles, un seul endroit ; un trait n'apporterait que de l'indirection.
- **Bloquer le repli du juge sur la réécriture** (D3) : casserait un comportement actuel.

## G. Journal des mises à jour des autres plans

**20/12, après l'exécution des parties A et B.**

- **État lu** (`SUIVI-DETAILLE.md`, `git log --all`, branches du fork `git ls-remote --heads origin`) : plans 0 à 6 et 16 exécutés ; 7 abandonné ; **8 exécuté sur la branche `perf/mesure`** (poussée, pas fusionnée ; elle touche `llm_client.rs` et `actions.rs`, pas les fichiers de ce plan) ; **9 à 15 pas encore exécutés**.
- **Plans 9 à 15 lus** : aucune référence à `compatible_provider`, `keyless`, `openAiOnly`, `getTranscriptionConfig`, aux tests par identifiant ni à une règle « ce fournisseur sert telle fonction ». **Aucun plan modifié.**
- **Point à surveiller, plan 11 (Weaver)** : son point A10 (« flux SSE à un seul format ») et son secours de fournisseur impliquent une règle de capacité. Elle devra se déclarer dans `providers.rs` (par exemple une `Feature` Weaver dans `serves`), pas dans le moteur ni le panneau. Règle écrite dans `AGENTS.md` (Backend Structure, `providers.rs`), que tout agent lit avant de coder.
- **`AGENTS.md`** : ligne `providers.rs` ajoutée.
- Plans exécutés (dont 4 et 16, qui citent `ProvidersCard` et `FeatureModelsCard`) laissés tels quels : archives.
