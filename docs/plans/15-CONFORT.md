# Plan 15 : statistiques, recherche dans les réglages, pastille sur le bon écran (réécrit le 2026-12-24)

> **Réduit le 24/12.** Gardé : statistiques, recherche dans les réglages, pastille sur l'écran où l'on écrit. Écarté : partie E. L'ancienne version reste dans l'historique git.
> **Exécution :** `superpowers:executing-plans`, test avant code, une revue indépendante par lot, lancée en parallèle.

**But :** voir ce que la dictée apporte, trouver un réglage en tapant son nom, avoir la pastille sous les yeux.
**Outils :** Rust (rusqlite, chrono), React, i18next. Aucune dépendance, aucun réglage en plus.

## A. Ce que le code fait déjà (0.3.13)

- `get_dictation_stats` compte les lignes de l'historique. **Celui-ci perd ses dictées après 30 jours** (réglage de conservation) : un total ou une série de jours calculés dessus seraient faux.
- Général montre les mots du jour et le temps gagné (frappe à 40 mots/min, parole **supposée** à 150). Historique montre une ligne « 30 derniers jours », écrite en dur quel que soit le réglage.
- La durée de parole est connue à l'arrêt (`samples.len()` dans `actions.rs`) mais n'est pas gardée. Silences retirés seulement si la détection de voix est active ; une prise de moins d'une seconde est complétée à 1,25 s.
- Les réglages sont répartis sur 11 pages, 7 types de sous-pages (`useSubPage`) et des sections repliées (`ExpertSection`). Aucune recherche.
- La pastille s'ouvre sur l'écran de la souris (`get_monitor_with_cursor`, `overlay.rs`), pas sur celui de la fenêtre où l'on écrit.

## B. Conception

| # | Statistiques |
|---|---|
| 1 | Un compteur par jour, à part de l'historique : date locale, dictées, mots livrés, mots dits, durée de parole. **Aucun texte, aucune application** |
| 2 | Rempli une fois avec l'historique encore présent, sans durée de parole (inconnue pour les anciennes dictées). Ensuite, mis à jour à chaque dictée enregistrée. Effacer l'historique ne l'efface pas. Reprise à partir de la plus ancienne dictée non étoilée : une étoile échappe au nettoyage et donnerait un « Depuis le … » faux |
| 3 | Mêmes dictées comptées qu'aujourd'hui : ni fichiers, ni Weaver, ni texte vide, ni champ sensible. Une dictée sans texte, retranscrite ensuite, est comptée à ce moment, à sa date |
| 4 | Rythme : mots dits / durée de parole, affiché à partir d'une minute mesurée. Seules comptent les prises de plus de 1,25 s, détection de voix active : `spoken_words` n'augmente que si `speech_ms` > 0. Il remplace les 150 supposés dans le temps gagné |
| 5 | Jours de suite : jours locaux consécutifs avec une dictée, jusqu'à aujourd'hui, ou hier si rien n'est encore dicté. Affiché à partir de 2 |
| 6 | Page « Statistiques », ouverte par un petit bouton à côté du compteur du jour (Général) ; d'abord placée dans Historique, déplacée après l'essai du 25/12. Mots, temps gagné, rythme, jours de suite, sur deux rangées si la place manque ; dessous, « Depuis le … : dictées, mots appris », puis les applications les plus utilisées de l'historique conservé |

| # | Recherche |
|---|---|
| 7 | Un champ en haut du menu. Dès qu'on tape, les résultats remplacent les pages ; champ vide, Échap ou résultat ouvert : le menu revient. Champ hors du `<nav>` ; entrées du menu resserrées et liste défilante, pour tenir en 720 × 600 |
| 8 | Cherche dans le titre, la description et le nom de la page, dans la langue affichée, sans accents ni majuscules ; tous les mots tapés doivent s'y trouver. Titre d'abord, description ensuite |
| 9 | Entrée ouvre le premier résultat ; flèches ou Tab pour les autres. La page s'ouvre, sous-page et section repliée comprises ; le réglage est amené à l'écran, entouré 2 s, et **sa ligne** reçoit le focus, jamais son bouton : Entrée ne peut rien actionner |
| 10 | Liste écrite à la main (`settingsIndex.ts`) : page, sous-page, clés du titre et de la description. Un réglage = une ligne (`.row-setting h2`) ou une carte de sous-page ; le reste (palettes, fournisseurs, profil Weaver) est ajouté à la main et ouvre sa page. Un test parcourt l'application et échoue si un réglage manque ou ne s'ouvre pas. Un réglage caché par un autre choix ouvre sa page |
| 11 | Réglages propres à macOS ou Linux et page Débogage : absents de la recherche |

| # | Pastille |
|---|---|
| 12 | Windows : écran de la fenêtre active ; à défaut, écran de la souris comme aujourd'hui. Weaver suit, par la même fonction. macOS et Linux inchangés |

## C. Tâches

### Lot 1 : statistiques
**Fichiers :** `src-tauri/src/managers/history.rs`, `src-tauri/src/commands/history.rs`, `src-tauri/src/actions.rs` (4 appels de `save_entry`), `src/bindings.ts`, `src/components/shared/StatFigure.tsx` (créé : `Figure` et la formule sortis de `TodayCounter.tsx`), `TodayCounter.tsx`, `HistorySettings.tsx`, traductions, `tests/today.spec.ts`, `tests/ui-refonte.spec.ts`.

**Interfaces :**
- Table `dictation_days(day TEXT PRIMARY KEY, dictations, words, spoken_words, speech_ms)`, créée et remplie dans une seule transaction, à côté de `ADDED_COLUMNS` (hors `MIGRATIONS`, pour qu'une version plus ancienne ouvre encore la base). Un échec est journalisé et n'empêche pas le démarrage.
- `save_entry(…, speech_ms: u64)`. Le compteur est mis à jour dans `insert_entry`, **avant** l'événement `Added` qui fait relire les chiffres. Un échec du compteur est journalisé et ne fait jamais échouer l'enregistrement.
- `struct Day { day: NaiveDate, dictations: u32, words: u32, spoken_words: u32, speech_ms: u64 }` ; `fn summary(days: &[Day], today: NaiveDate) -> Summary { dictations, words, words_today, since: Option<NaiveDate>, pace: Option<u32>, streak: u32 }` (pur).
- `DictationStats` gagne `since: Option<String>`, `pace: Option<u32>`, `streak: u32` ; `dictations`, `words` et `words_today` viennent du compteur.
- `minutesSaved(words: number, pace: number | null): number`, avec 150 à défaut, jamais négatif.

- [x] Tests Rust, vus en échec d'abord : `days_outlive_the_history` ; `the_counter_starts_from_the_kept_history_once` ; `files_drafts_and_empty_takes_are_not_counted` ; `an_empty_take_transcribed_later_counts_on_its_day` ; `a_streak_holds_until_the_end_of_the_next_day` ; `pace_needs_a_minute_of_speech` ; `old_words_never_make_a_pace` ; `an_older_version_still_opens_the_database`.
- [x] Tests d'écran : rythme utilisé et cité dans Général ; quatre chiffres dans Historique, trois sans rythme, rien sans dictée.
- [x] Commit `feat(stats): days, pace and time saved outlive the history`.

### Lot 2 : recherche
**Fichiers :** créer `src/lib/settingsIndex.ts`, `src/components/SettingsSearch.tsx` ; modifier `Sidebar.tsx`, `App.tsx`, `ui/SubPage.tsx`, traductions ; créer `tests/search.spec.ts`.

**Interfaces :**
- `type SettingEntry = { section: SidebarSection; sub?: string; title: string; description?: string }` ; `SETTINGS_INDEX: SettingEntry[]` ; `searchSettings(query: string, entries: SettingEntry[], t: TFunction): SettingEntry[]` (pur).
- `RevealContext: React.Context<string | null>` (sous-page à ouvrir), lu par `useSubPage` comme valeur de départ.
- `App` : `reveal(entry)` change de page et incrémente `visit` ; un effet cherche ensuite le titre dans la page, ouvre le `<details>` parent, fait défiler et donne le focus (dans un `requestAnimationFrame`, après celui de `SubPage`). Toute autre navigation remet le contexte à `null`.
- `useSubPage` : « Retour » rend le focus à la carte, même ouverte par la recherche.

- [x] Tests, vus en échec d'abord : `é` trouve comme `e` ; « micro » ouvre Microphone par Entrée, avec le focus ; réglage dans une sous-page ; réglage dans une section repliée ; aucun résultat, dit et annoncé ; Échap rend le menu ; Débogage absent ; Entrée sur un raccourci ne lance pas la capture ; un clic sur l'onglet ne rouvre pas la sous-page ; **chaque réglage affiché est dans la liste, et chaque entrée s'ouvre**.
- [x] Captures de référence où figure le menu : régénérées.
- [x] Rendu regardé en 720 × 600 (taille minimale), clair et sombre, en français.
- [x] Commit `feat(ui): find a setting by its name`.

### Lot 3 : pastille
**Fichiers :** `src-tauri/src/overlay.rs`.
- `fn target_monitor(app: &AppHandle) -> Option<tauri::Monitor>` remplace les deux appels de `get_monitor_with_cursor` : l'écran qui contient le centre de la fenêtre active (`GetWindowRect`), par le test déjà utilisé pour la souris, puis repli sur la souris.
- [x] Test : `the_monitor_of_the_active_window_wins` (choix pur, deux écrans, coordonnées négatives, fenêtre inconnue → souris).
- [x] Commit `fix(overlay): the pill opens on the screen being typed in`.

### Lot 4 : fin
- [x] Revue de l'ensemble, toute la suite Rust et d'écran, suivi des plans, version, compilation, installation, essai réel, publication.

**Bilan (25/12) :** codé sur `feat/confort`, version 0.3.14. Essai réel fait : statistiques, recherche et pastille fonctionnent. 1 067 tests Rust et 229 tests d'écran réussis, sans aucun échec : les captures de la page Apparence, périmées depuis novembre, sont renouvelées. Trois revues indépendantes (plan ; statistiques et pastille ; recherche et ensemble), toutes les corrections prises. Sans test automatique : l'ordre fenêtre puis souris sur deux vrais écrans.

## D. À vérifier en revue

1. Base ouverte par la version précédente, puis de nouveau par celle-ci : aucune erreur, aucun double compte.
2. Dictée à cheval sur minuit ; changement d'heure ; retour en arrière de l'horloge.
3. Compteur en échec ou base verrouillée : la dictée est collée et enregistrée comme avant.
4. Recherche pendant une dictée, et langue changée pendant la recherche.
5. Bureau ou barre des tâches actifs, fenêtre à cheval sur deux écrans, zooms différents : la pastille reste entière sur un écran.

## E. Écarté

| Partie de l'ancien plan | Raison |
|---|---|
| Pastille déplaçable, 6 positions, place par écran | Visible seulement pendant une dictée : il faudrait un mode à part pour la placer |
| Clic droit sur la pastille | Un menu peut prendre le focus et gêner le collage |
| File des messages, pause au survol, « Tout couper » | Un clic ferme déjà un message ; tout couper cacherait de vraies erreurs |
| Statistiques par catégorie, vitesse de frappe réglable | Les applications les plus utilisées suffisent ; un réglage de plus pour une estimation |

## F. Règles

Règles communes du suivi. Aucun test qui prend le clavier, le focus, le micro ou le presse-papiers. Tests lourds l'un après l'autre. Traductions en anglais et en français ; les autres langues reçoivent le texte anglais.
Essai réel : regarder Général et Historique après une dictée ; chercher « micro » puis « coller » ; dicter dans une fenêtre du second écran, la souris sur le premier.
