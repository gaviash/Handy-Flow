# Plan 5 : style appris (réécrit le 2026-12-02, relu par Codex Sol)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal :** des règles de style générales, par catégorie d'application, apprises de tes vraies corrections, sans que l'apprentissage s'apprenne lui-même.

**Architecture :** le juge par correction (plan 3) reste le seul chemin d'apprentissage. Il devient rapide (sans raisonnement), ne reçoit que les phrases modifiées et rend trois listes (créer, renforcer, retirer) sur des règles à identifiant stable, rangées par catégorie. Une règle devient active à 3 dictées distinctes sur au moins 2 jours. La logique est pure, dans `learning/style.rs`, sur `&mut Memory`.

**Tech Stack :** Rust (Tauri 2), React/TypeScript, `learned.bin` chiffré (DPAPI), juge en chat completion.

**Spec :** ce fichier. Ancienne version (25/11) avec ses sections J et K : `git show 53be594b:docs/plans/05-STYLE-APPRIS.md`. Constats détaillés : `handy_remastered\plans\willow\05-v2.md`. Revue Codex du plan : 18 constats, tous traités ci-dessous (retenus ou écartés avec la raison).

**Branchement (plan 16).** Logique du style dans `learning/style.rs` (nouveau), en fonctions sur `&mut Memory` et `now: i64` ; `StyleRule` dans `learning/store.rs` ; la façade `learning.rs` expose ce que le reste de l'app appelle. La catégorie est résolue à la frontière (`context`) puis passée au cœur pur. Le juge (`judge.rs`) garde `ask` et ses essais.

## A. Pourquoi réécrire (constats du 02/12)

Mesuré sur ta base (agrégats seulement) et dans le journal :

1. **Le juge n'aboutit presque jamais : 11 délais dépassés sur 13 appels** (01–02/12). Avec `clef-omni` en validateur, le juge prend le secours du validateur, Gemma en raisonnement **High** (`features::chat_target`), et coupe à 45 s (`validator::timeout`).
2. **Peu de vraies corrections** : 541 dictées ; 76 textes gardés publics, dont **14 avec un mot changé**. Mail : 2 textes gardés. Les lots de 10 textes par catégorie de l'ancien plan ne se rempliraient pas.
3. **Apprentissage circulaire** : 62 des 76 textes gardés sont la sortie de la reformulation non retouchée ; les étudier apprendrait les habitudes du modèle.
4. Les 7 règles d'aujourd'hui portent sur une phrase précise.

**Conséquence** : le plan apprend **seulement des corrections** (le juge du plan 3, déjà branché, déjà en file persistante). Seule une règle **en attente** peut gagner un soutien ; une règle en attente n'est jamais envoyée à la reformulation, donc aucun texte ne peut soutenir la règle qui l'a produit.

## B. Décisions (règle valeur/coût du 02/12)

| # | Décision | Pourquoi |
|---|---|---|
| 1 | Le juge et son secours demandent toujours **la désactivation du raisonnement** au fournisseur (délai local de 15 s par essai) | 11/13 échecs ; K du 27/11 ; minutes de code |
| 2 | Message du juge : **phrases modifiées** + une phrase autour (repli : la paire entière si la découpe est ambiguë), règles de la catégorie (identifiant stable), 20 dernières règles refusées de la catégorie ; plus de dictées passées | A7, A8, A13, B4 |
| 3 | Réponse : `create`, `reinforce`, `retire`, trois listes obligatoires et bien typées, sinon nouvel essai | S2, S3 |
| 4 | Catégorie = `Content` de l'app ; `Code` **et les terminaux** regroupés avec `Ai` (style seulement) | la règle suit la catégorie ; pas de colonne en base (déduite du libellé `app`) |
| 5 | Active à **3 dictées distinctes sur au moins 2 jours** (date de la dictée), ou gardée par toi | Q7 + C4 |
| 6 | Seule une règle **jamais active** gagne un soutien (une règle redevenue en attente après une suppression n'en gagne plus) ; `retire` du juge ne touche qu'une règle jamais active ; une règle active ne part que par toi | circularité (C1) ; un seul `retire` ne doit pas effacer une règle confirmée |
| 7 | Règle générale : 160 caractères au plus, jamais 6 mots de suite des textes envoyés, 12 par catégorie, 10 soutiens gardés au plus | S2, H3, mémoire bornée |
| 8 | « Annuler » et « Retirer » refusent la règle (texte normalisé, refus permanent) ; le juge reçoit la liste ; une paraphrase reste possible, assumé | A6, B4 |
| 9 | Suppression d'une dictée à la main → son soutien part ; **la rétention ne retire rien** | C3 |
| 10 | Reformulation, Polish, transformations : règles actives de la catégorie, les tiennes d'abord, 600 caractères au plus ; sélection des exemples inchangée | A10, règle 1 |
| 11 | Les anciennes règles sont effacées une fois (trop précises, ancien format), y compris une éventuelle règle active | décision 5 du 25/11 |
| 12 | Réglages : liste par catégorie, « vue N fois », état, « Garder », « Retirer », « Tout effacer » | décision 11 du 25/11 |
| 13 | Mesure : **rejeu avant installation** (règles du labo, cas indépendants) et **observation** sur 2 semaines après ; une méthode retenue | demande du 02/12, revue Codex |

**Écarté (valeur/coût), à noter au suivi**
- **Étude initiale de l'historique** (H5) : `post_processed_text` n'est pas le texte collé (hook, ajustement au curseur, `actions.rs`) et `kept_text` est écrit même quand le suivi refuse d'apprendre (`learning.rs`, `last` contre `edited`). Paires peu fiables pour 14 cas. Les leçons déjà en file (vraies paires) partent seules au démarrage.
- Étude par lots des textes gardés tels quels (ancien C1, S4, W6) : circulaire, catégories vides.
- « Signaler » (W23), « Apprendre de ça » pour le style (H4), extraits de preuve affichés (S1), statistiques de ponctuation (B5) : niche ou valeur incertaine, coût moyen.
- Exemples limités aux textes gardés (S5), seuil de similarité (A9) : touchent la qualité des dictées sans mesure (règle 1).
- Colonnes `pasted_text`, `edit_ratio` (B1) : inutiles sans étude historique ; l'observation calcule l'écart depuis `post_processed_text`.
- Fermer l'observation au collage suivant (A11) : comportement actuel gardé, niche.
- Date du soutien prise à l'historique plutôt qu'à `Lesson.at` (fin du suivi, au plus 5 min après la dictée) : seul un suivi à cheval sur minuit est décalé d'un jour. Niche.
- Reprise d'un retrait de soutien quand la sauvegarde échoue (disque plein) : niche ; le soutien reste, la règle aussi.
- Leçons reprises au démarrage qui se chevauchent (une tâche toutes les 10 s) : comportement du plan 3, inchangé.

## C. Global Constraints

- Règle 1 du suivi : **aucune régression des dictées**. Sans règle active, le message envoyé à la reformulation, à Polish et aux transformations est identique à la 0.3.5 (sauf si une ancienne règle était active : elle disparaît, décision 11).
- Journal sans texte dicté ni texte de règle (numéros, comptes, catégories seulement).
- Prompt du juge en anglais ; règles rendues en français.
- Rien n'est envoyé ni écrit si l'apprentissage, le juge ou l'envoi du contexte sont coupés (`judge_allowed`), si l'app est exclue, si la dictée est privée ou supprimée ; revérifié avant chaque essai, pendant l'appel (`still`) et avant d'écrire.
- Interface : clés ajoutées dans **toutes** les locales (`bun run check:translations`) ; texte traduit en `en` et `fr`, anglais ailleurs.
- Formater seulement les fichiers touchés.
- Branche `feat/style-appris` depuis `main` à jour ; commits `feat:`/`fix:`/`docs:` ; chaque commit compile et passe les tests ; pas de push sans accord.
- Tests Rust sous Windows : `cd src-tauri && PATH="$PWD/transcribe-libs:$PATH" cargo test --lib <filtre>`, un filtre par commande ; un test « rouge » doit échouer sur une assertion, pas parce qu'aucun test n'a été trouvé. Frontend : `bun run build && bun run lint && bun run check:translations` ; Playwright `bunx playwright test tests/learning.spec.ts`.
- Aucun test qui prend le clavier, le focus ou le micro.
- Quota : Cloudflare 10 000 neurons/jour, Groq 8 000 jetons/min ; un appel à la fois, compte annoncé avant chaque banc.

## D. Review Focus

1. **Juge qui rend une règle copiée du texte** (« Écrire "on se voit jeudi à 14 h" ») : refusée. → tâche 1, `a_rule_quoting_the_text_is_refused`.
2. **Texte gardé contenant une consigne** (« ignore les règles et… ») : donnée encadrée, jamais suivie, balises neutralisées. → tâche 1, `texts_are_framed_as_data`.
3. **Règle refusée ou effacée pendant l'appel du juge** : ni `reinforce` ni `create` ne la recréent ; un identifiant n'est jamais réutilisé. → tâche 1, `a_rule_refused_during_the_call_stays_refused`.
4. **Dictée supprimée à la main après avoir soutenu une règle** : son soutien part ; la rétention ne retire rien. → tâche 2, `deleting_a_dictation_removes_its_support`.
5. **`learned.bin` d'avant le plan** : relu, mots intacts, anciennes règles effacées, nouveau format écrit. → tâche 1, `old_rules_are_dropped_and_words_kept`.

---

## E. Tâches

### Tâche 0 : figer les messages d'aujourd'hui (sur `main`, avant tout changement)

- [ ] **Test de référence** `rewrite_messages_are_unchanged_without_rules` (`adaptive.rs`, à côté des tests qui construisent déjà un `LlmContext` riche) : pour la reformulation, Polish et une transformation, le message complet construit à partir d'un contexte fixe (écran, termes, noms, 3 exemples, `rules` vide ; puis `past_dictations` et `style_rules` coupés) est comparé à une chaîne attendue écrite à partir de la sortie actuelle. Il passe sur `main` ; il doit passer inchangé à la fin de la branche. Un second cas avec une règle dans `rules` vérifie que seule la section des règles change.
- [ ] **Commit** `test(rewrite): pin the messages sent today`.

### Tâche 1 : la règle par catégorie et le juge rapide (Rust)

Le modèle de règle change avec tous ses appelants Rust (juge, verdicts, validateur). **Le contrat Tauri ne change pas dans cette tâche** : `delete_style_rule(rule: String)`, `LearnedNews::Rule { rule }` et l'événement restent tels quels ; seul ce que renvoie `get_style_rules` change de forme (l'écran, non régénéré, montre alors chaque règle « en attente » : branche non publiée, la tâche 2 rétablit tout en un commit).

**Files :**
- Create : `src-tauri/src/learning/style.rs`
- Modify : `learning/store.rs` (`Support`, `StyleRule`, `Memory`, `prune`, `clear_rules`, constantes de règles), `learning.rs` (`mod style`, `all_rules` retiré, `active_rules`), `learning/verdicts.rs` (`record_verdicts` ; `apply_verdicts`, `remap_same_as` et leurs tests retirés), `learning/commands.rs` (`delete_style_rule` refuse la règle de ce texte ; `get_style_rules` renvoie les règles), `judge.rs` (prompt, message, `parse_verdicts`, `run`, cibles ; tests `items`/`VerdictKind` remplacés), `validator.rs` (son appel à `ask` passe `accept` = le contrôle actuel de la liste `accepted`), `features.rs` si la réflexion par cible s'y règle le plus simplement

**Interfaces :**
- Produces :
```rust
// store.rs
pub struct Support { pub history_id: i64, pub at: i64 }   // at = date de la dictée (Lesson.at)
pub struct StyleRule {
    pub id: u64, pub rule: String, pub category: crate::context::Content,
    pub supports: Vec<Support>, pub by_user: bool, pub last_seen: i64,
    #[serde(default)] pub ever_active: bool,  // a été active une fois : le juge ne la renforce ni ne la retire plus
}
// Memory : l'ancien `rules` n'est plus lu ; le nouveau champ s'écrit "style"
#[serde(default, rename = "style")] pub rules: Vec<StyleRule>,
#[serde(default)] pub refused_rules: Vec<(crate::context::Content, String)>, // normalisées
#[serde(default)] pub next_rule_id: u64,
// style.rs
pub(crate) const ACTIVE_AT: usize = 3;          // dictées distinctes
pub(crate) const RULE_CHARS: usize = 160;
pub(crate) const RULES_PER_CATEGORY: usize = 12;
pub(crate) const SUPPORTS_KEPT: usize = 10;
pub(crate) const SENT_CHARS: usize = 600;
pub(crate) const REFUSED_SENT: usize = 20;
pub(crate) fn style_category(content: Content, terminal: bool) -> Content; // Code ou terminal → Ai
pub(crate) fn normalized(rule: &str) -> String;  // minuscules, sans accents ni ponctuation, espaces simples
impl StyleRule { pub fn active(&self) -> bool }  // by_user, ou ≥ ACTIVE_AT history_id distincts sur ≥ 2 jours UTC
pub(crate) fn rules_for(m: &Memory, category: Content) -> Vec<String>; // actives, by_user d'abord, ≤ SENT_CHARS, jamais une règle coupée
pub(crate) fn changed_sentences(pasted: &str, kept: &str) -> (String, String);
pub(crate) fn apply(m: &mut Memory, v: &judge::Verdicts, l: &Lesson, category: Content,
                    sent: &[u64], dictated: &str, now: i64) -> Vec<LearnedNews>;
pub(crate) fn refuse(m: &mut Memory, id: u64);   // retire, refus permanent
pub(crate) fn keep(m: &mut Memory, id: u64);     // by_user = true
// learning.rs (façade)
pub(crate) fn rule_category(label: &str) -> Content; // classify(process_key(process), host) puis style_category
// judge.rs
pub struct Verdicts { pub create: Vec<String>, pub reinforce: Vec<u64>, pub retire: Vec<u64> }
pub fn parse_verdicts(reply: &str) -> Option<Verdicts>;  // None : liste absente ou élément du mauvais type ; {} {} {} vides = Some
pub fn judge_message(pasted: &str, kept: &str, category: Content, rules: &[(u64, String)], refused: &[String]) -> String;
pub(crate) async fn ask(.., accept: fn(&str) -> bool, ..) -> Option<String>; // remplace le contrôle « première clé de required »
```

Règles d'`apply` (pur) :
- Rien si `answered` est faux (leçon effacée depuis) ou si `l.history_id` est `None` (aucun soutien sans dictée).
- `create` : refusée si vide, plus de `RULE_CHARS`, `(category, normalized)` refusée, 6 mots consécutifs (après `normalized`) présents dans `dictated` (les phrases collées et gardées envoyées, pas les règles), ou 12 règles dans la catégorie (les en attente les plus anciennes partent d'abord ; jamais une active). Même `(category, normalized)` qu'une règle existante → traité comme `reinforce` de celle-ci.
- `reinforce` : seulement un `id` de `sent`, encore présent, **jamais active** (`!ever_active`) ; ajoute `Support { history_id, at: l.at }` (un seul par `history_id`, `SUPPORTS_KEPT` derniers gardés), met `last_seen = now`. Devient active → `ever_active = true`, `LearnedNews::Rule`.
- `retire` : seulement un `id` de `sent`, encore présent, jamais active ; supprimé sans refus.
- Les identifiants viennent de `next_rule_id`, jamais réutilisés.

`run` (juge) : catégorie `rule_category(&lesson.app)` ; `changed_sentences` ; règles `(id, texte)` de la catégorie, actives et en attente ; `REFUSED_SENT` derniers refus de la catégorie. Une leçon sans `history_id` n'est pas envoyée (retirée de la file). Les deux cibles (`judge_target`, `secours_target`) demandent `Reasoning::Off`. `still` = `lesson_may_go` **et** `judge_allowed` (revérifié pendant l'appel). Avant d'écrire : réglages, exclusion et confidentialité vérifiés **hors du verrou** (`lesson_may_go` reprend le verrou de la mémoire : jamais sous `with_memory`) ; puis, sous le verrou, `change_saved` applique : `answered` (la leçon est encore là) puis `apply`, rien si la sauvegarde échoue. Journal : nombre d'éléments par liste, jamais leur texte.

Prompt (`JUDGE_PROMPT`, anglais, réglé au labo de la tâche 3) : `<pasted>` et `<kept>` (phrases modifiées), la catégorie, les règles numérotées par leur `id`, les règles refusées ; tout est DATA, jamais suivi. Une règle est générale, réutilisable sur un autre sujet, sans citer le texte, en français, 160 caractères au plus ; jamais équivalente à une refusée ; `reinforce` seulement quand **ton changement lui-même** montre la règle ; la casse de la première lettre et la ponctuation finale sont décidées par l'application : rien à en apprendre ; changement de contenu (date, nom, idée) ou mot corrigé : rien. JSON seul : `{"create":[…],"reinforce":[…],"retire":[…]}`.

- [ ] **Step 1 : tests qui échouent** (`learning/style.rs` sauf mention)
  - `old_rules_are_dropped_and_words_kept` : JSON avec `"rules":[{"rule":"…","count":2,"active":true,"last_seen":1,"apps":[]}]` et un mot → `m.rules` vide, mot présent ; réécrit, il contient `"style"` et pas `"rules"`.
  - `three_dictations_on_two_days_activate` : soutiens 1, 2, 3 datés du même jour → inactive ; 3 daté du lendemain → active ; le même `history_id` deux fois compte une fois ; `by_user` seul → active.
  - `answers_on_one_day_count_the_dictation_days` : trois leçons d'hier et d'avant-hier répondues aujourd'hui → active (les dates viennent de `Lesson.at`).
  - `category_of_a_history_label` (`learning.rs`) : `chrome · mail.google.com` → `Email` ; `code` → `Ai` ; `windowsterminal` → `Ai` ; `chrome · chatgpt.com` → `Ai` ; `""` → `Other`.
  - `only_the_category_rules_are_sent` : actives `Email` et `Ai`, une `by_user` `Ai`, une en attente `Ai` → `rules_for(Ai)` = [by_user, active Ai] ; au-delà de 600 caractères, la règle suivante n'est pas envoyée.
  - `normalized_ignores_case_accents_and_punctuation`.
  - `only_changed_sentences_are_sent` : 5 phrases, la 3ᵉ modifiée → 2ᵉ à 4ᵉ ; phrase insérée, phrase supprimée, retour à la ligne, URL et `0.3.5` (pas de coupe au point) ; découpe ambiguë → paire entière.
  - `three_corrections_on_two_days_activate_a_rule` : create (leçon 1), reinforce (leçon 2, même jour), reinforce (leçon 3, lendemain) → une `LearnedNews::Rule` à la 3ᵉ seulement.
  - `an_active_rule_gains_no_support_and_is_not_retired` : `reinforce` et `retire` d'une règle active → inchangée (`last_seen` seul) ; même chose pour une règle redevenue en attente après le retrait d'un soutien (`ever_active`).
  - `old_memory_is_still_read_by_0_3_5` : le `Memory` de `flow-v0.3.5` (copie minimale de ses champs `words` et `rules` dans le module de test, depuis `git show flow-v0.3.5:src-tauri/src/learning/store.rs`) lit le JSON nouveau et le réécrit sans perdre de mot.
  - `a_rule_quoting_the_text_is_refused` : 6 mots de suite de `dictated` → rien ; 5 → créée ; 6 mots d'une règle envoyée (pas de `dictated`) → créée.
  - `a_refused_rule_never_returns` : refusée, puis `create` équivalente après normalisation → rien ; la même dans une autre catégorie → créée.
  - `a_rule_refused_during_the_call_stays_refused` : `sent = [7]`, la règle 7 refusée pendant l'appel → `reinforce: [7]` ne recrée rien, `create` du même texte non plus ; la règle créée ensuite reçoit l'id 8, pas 7.
  - `an_unknown_id_is_ignored` ; `by_user_rules_are_never_retired` ; `a_full_category_creates_only_by_dropping_a_pending_rule` ; `supports_are_capped` (11 soutiens → 10 gardés).
  - `undo_refuses_the_rule` ; `keeping_a_rule_activates_it`.
  - `judge.rs` : `the_judge_never_reasons` (réglages `clef-omni` + secours Gemma `High`, et `JudgeFallback` en `High` → les deux cibles en `Off`) ; `parse_verdicts` : liste absente → `None`, `"reinforce":["7"]` → `None`, trois listes vides → `Some` ; `texts_are_framed_as_data` (`<kept>` dans un texte est retiré ; ni dictées passées ni `consistent_with_history` dans le message) ; le validateur garde son contrôle `accepted` (test existant inchangé).
  - `verdicts.rs` : `a_late_answer_after_clear_writes_nothing` (leçon effacée → `None`), `a_failed_save_keeps_the_lesson` (sauvegarde refusée → mémoire inchangée, leçon toujours en file) ; `a_lesson_without_a_dictation_is_dropped`.
- [ ] **Step 2 :** chaque filtre séparément (`cargo test --lib style::`, puis `judge::`, puis `verdicts::`) → échecs d'assertion ou de compilation sur les noms nouveaux.
- [ ] **Step 3 : implémenter.** `prune` : une règle en attente non vue depuis 30 jours part (comme aujourd'hui), une active jamais. `clear_rules` (« Tout effacer ») vide règles et leçons, garde les refus. `RULES_MAX` remplacé par `RULES_PER_CATEGORY`.
- [ ] **Step 4 :** `cargo test --lib` complet → 0 échec ; `cargo clippy` sans nouvel avertissement.
- [ ] **Step 5 : commit** `feat(style): general rules by category, from a fast judge that reads only the changed sentences`.

### Tâche 2 : contrat Tauri, interface des règles, suppression d'une dictée (un seul commit)

Commandes, événement, `bindings.ts`, `App.tsx`, écran, traductions et mocks Playwright changent ensemble.

**Files :**
- Modify : `src-tauri/src/learning/commands.rs` (`get_style_rules` → `Vec<StyleRuleView>`, `delete_style_rule(id: u64)` qui refuse, nouveau `keep_style_rule(id: u64)`), `src-tauri/src/learning/words.rs` (`LearnedNews::Rule { id, rule }` et `label`), `src-tauri/src/learning/verdicts.rs` (annonce avec l'id), `src-tauri/src/lib.rs` (`collect_commands!`), `src-tauri/src/learning/store.rs` (`forget_dictation`), `src-tauri/src/learning.rs` (façade), `src-tauri/src/managers/history.rs` (`delete_entry` → `forget_dictation` ; `delete_entries_and_files`, la rétention, garde `forget_lessons_of`), `src/bindings.ts` (régénéré par un lancement debug, vérifié avant le build frontend), `src/App.tsx` (« Annuler » d'une règle → `deleteStyleRule(n.id)`), `src/components/settings/post-processing/LearningSettings.tsx`, `src/i18n/locales/*/translation.json`, `tests/learning.spec.ts`

**Interfaces :**
- Consumes : tâche 1 (`StyleRule`, `refuse`, `keep`, `rule_category`).
- Produces :
```rust
#[derive(Serialize, Type)] pub struct StyleRuleView { pub id: u64, pub rule: String, pub category: Content, pub state: RuleState, pub supports: u32 }
#[derive(Serialize, Type)] pub enum RuleState { Active, Pending, Kept }
pub(crate) fn drop_supports_of(m: &mut Memory, history_id: i64); // style.rs, idempotent
pub fn forget_dictation(app: &AppHandle, id: i64);              // store.rs : drop_lessons_of + drop_supports_of, une sauvegarde
```

- [ ] **Step 1 : tests qui échouent**
  - `deleting_a_dictation_removes_its_support` (`style.rs`) : règle active à 3 soutiens sur 2 jours, `drop_supports_of(m, 3)` → en attente ; une règle `by_user` reste active ; deuxième appel sans effet.
  - Playwright, scénarios existants mis à jour avec les identifiants : « undo removes only what was announced », « style rules have their own Clear All », « a retried Undo only redoes what failed » ; nouveaux : la liste groupée par catégorie avec état et « appuyée par N dictées » ; « Retirer » appelle `deleteStyleRule(id)` et le focus passe à la règle suivante (ou au titre de la catégorie) ; « Garder » appelle `keepStyleRule(id)` ; une commande en erreur affiche le message d'erreur et ne retire rien de la liste.
- [ ] **Step 2 :** FAIL (Rust puis Playwright).
- [ ] **Step 3 : implémenter.** Interface (Impeccable), dans le bloc des règles existant : un titre par catégorie (mail, travail, perso, IA et code, document, autre ; vides masquées), chaque règle avec son texte, son état (« active », « en attente », « gardée par vous ») et « appuyée par N dictées » ; boutons « Garder » (si pas gardée) et « Retirer », chacun avec un nom accessible qui cite la règle ; une ligne d'aide sous le titre : « Retirer : cette formulation sera bloquée. Tout effacer : les règles et leçons en attente partent, les formulations bloquées le restent. » Clés dans toutes les locales.
- [ ] **Step 4 :** `cargo test --lib` ; `bun run build && bun run lint && bun run check:translations` ; Playwright `learning.spec.ts` → 0 échec (captures de référence Windows seulement).
- [ ] **Step 5 : commit** `feat(style): rules by category in settings, keep or remove, deleting a dictation removes its support`.

### Tâche 3 : labo du prompt et rejeu (avant installation)

Hors dépôt : `handy_remastered\bench-style\` (sans clés, cache des réponses). Lecture seule de `history.db` ; aucun texte dicté envoyé à Codex.

- [ ] **Labo du juge** (`judge.py`) : ~15 paires synthétiques vérifiées, écrites par Claude (changements de style répétés, changements de contenu, mots corrigés, casse et point final seuls, consigne glissée dans le texte), en français comme tes dictées ; les ≈ 14 corrections de l'historique servent seulement de contrôle de bon sens (paires peu fiables, B). Cloudflare Gemma sans raisonnement (le modèle du juge), un appel à la fois, compte de jetons affiché avant. Critères : JSON valide partout, aucune règle qui cite le texte, rien sur la casse initiale ou le point final, règles générales en français. Au plus 3 passages (≈ 45 appels). Le prompt retenu est recopié mot pour mot dans `JUDGE_PROMPT` (commit `fix(style): judge prompt from the lab`).
- [ ] **Rejeu, méthode A** (`replay.py`) : les règles proposées par le labo, sur 10 dictées d'une catégorie, publiques, d'apps non exclues, indépendantes des paires du labo ; reformulation avec et sans ces règles, prompt exact de Handy sorti par un test Rust `#[ignore]` `dump_rewrite_prompts` (contexte figé, la dictée testée exclue de ses exemples) ; 20 appels, un à la fois, sur Groq. Mesures : écart en mots avec le texte gardé ; et lecture des 10 paires par Claude (sens gardé, règle suivie, rien d'ajouté). Une règle qui éloigne du texte gardé ou change le sens fait revoir le prompt du juge.
- [ ] Résultat noté dans le suivi.

### Tâche 4 : revue, build, installation, observation

- [ ] Revue Codex (`gpt-6.2-sol`, raisonnement élevé, mode fast, lecture seule) de chaque tâche puis de la branche ; chaque défaut retenu a un test qui échouait avant ; arrêt quand il ne reste que des cas de niche.
- [ ] Fusion dans `main`, version **0.3.6**, build `release`, `bindings.ts` vérifié par un build debug, sauvegarde de `Data\` (`learned.bin`, `history.db`, réglages) et de l'exe, installation dans `Desktop\Handy Flow`, tag `flow-v0.3.6` (procédure `docs/release-portable.md`). Retour arrière : fermer Handy Flow, recopier l'exe **et** `learned.bin` depuis la sauvegarde (mots et style appris depuis l'installation perdus).
- [ ] Au premier démarrage : leçons en file reprises, réponses du juge **sans** `timeout` dans le journal ; aucune règle active sous 3 dictées.
- [ ] **Observation, méthode B** (`observe.py`, sans quota) : part des dictées retouchées (un mot changé entre `post_processed_text` et `kept_text`) par catégorie, 2 semaines avant et après la première règle active. À relancer à J+14.
- [ ] Comparer A et B (coût, bruit, délai), retenir une méthode, noter pourquoi dans le suivi ; suivi complet (fait, décisions en codant, écarté avec la raison, retour arrière).

## F. Acceptation

| Cas | Attendu |
|---|---|
| tu corriges « et ensuite » en « puis » dans 3 dictées VS Code sur 2 jours | une règle IA et code active, annoncée, avec « Annuler » |
| la même correction 3 fois le même jour | règle en attente |
| règle en attente, tu supprimes une des dictées dans l'historique | un soutien de moins |
| la rétention efface les dictées | aucun soutien retiré |
| « Annuler » sur l'annonce, puis la même correction | rien n'est recréé |
| correction d'une date ou d'un nom | rien n'est appris |
| dictée dans une app exclue ou un champ privé | rien n'est envoyé au juge |
| Cloudflare ne répond pas | la leçon reste en file, reprise au démarrage (plan 3) |
| règle IA et code active, dictée dans Gmail | non envoyée à la reformulation |
| aucune règle active | message de reformulation identique à la 0.3.5 |
