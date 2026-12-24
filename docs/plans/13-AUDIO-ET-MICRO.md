# Plan 13 : alerte « aucun son » (réécrit le 2026-12-24)

> **Réduit le 24/12.** L'ancien plan (diagnostic du son, fin de parole, choix du micro, limites de durée) reste dans l'historique git. Une seule partie est gardée ; les raisons sont en partie D.
> **Exécution :** `superpowers:executing-plans`, test avant code, une revue indépendante par lot, lancée en parallèle.

**But :** savoir pendant la dictée, et non après, que le micro n'envoie rien.
**Architecture :** le récepteur audio signale le premier son ; un fil le surveille pendant la dictée et prévient la pastille.
**Outils :** Rust, React. Aucune dépendance, aucun réglage en plus.

## A. Ce que le code fait déjà (0.3.12)

- `CaptureSink` (`audio_toolkit/audio/sink.rs`) sait si un son non nul est arrivé (`heard_sound`), mais ne le dit qu'à la fin (`input_silent`).
- `OpenMicrophone::failed` (`managers/audio.rs`) passe à vrai dès que le micro tombe en panne (débranché, 5 s sans données, 10 s sans démarrer). Personne ne le lit pendant la dictée.
- Après la dictée : notices `MicrophoneSilent` et `MicrophoneLost`, et le début enregistré avant la panne est transcrit. Seul trou : après un changement de micro en pleine dictée, la fin ne dit rien ; corrigé au lot 1.

## B. Conception

| # | Décision |
|---|---|
| 1 | Alerte si **aucun son non nul** n'est arrivé 5 s après le début, ou dès que le micro tombe en panne |
| 2 | « Aucun son » = zéros exacts, ou aucune donnée. Une voix faible, un souffle ou une pièce calme ne déclenchent rien |
| 3 | Après un premier son, un silence ne déclenche plus rien : les micros à porte de bruit envoient des zéros entre les mots |
| 4 | Micro silencieux : l'alerte s'efface seule au premier son. Micro en panne ou changé en pleine dictée : elle reste, car plus rien n'est enregistré jusqu'à la dictée suivante. Elle n'arrête pas la dictée et n'annule rien |
| 5 | Affichage : dans la pastille, à la place de l'onde, l'icône d'avertissement et « Micro muet » (vrai aussi pour une panne après un premier son, et assez court pour la pastille). Même rendu en compact et en Live, et même si le texte de la pastille est masqué. La croix d'annulation reste |
| 6 | Pas de `NoticeCode` : `notices::raise` remplace la pastille et sa croix, alors que la dictée continue. C'est un état de la dictée, pas un échec terminé |
| 7 | Pastille masquée : pas d'alerte en direct ; la notice de fin reste |

## C. Tâches

### Lot 1 : le moteur
**Fichiers :** `src-tauri/src/audio_toolkit/audio/sink.rs`, `sink/tests.rs`, `src-tauri/src/managers/audio.rs`, `src-tauri/src/overlay.rs`, `src-tauri/src/utils.rs` (réexport si besoin), `src-tauri/src/actions.rs`.

**Interfaces :**
- `CaptureSink::new(vad, policy, on_levels, on_audio, ready, heard: Arc<AtomicBool>)` : `heard` remplace le champ `heard_sound: bool`.
- `RecordingReadiness::sound(&self) -> SoundCheck` ; `#[derive(Clone)] pub struct SoundCheck { heard: Arc<AtomicBool>, failed: Arc<AtomicBool> }` ; `pub fn missing(&self, elapsed: Duration) -> bool`.
- `const NO_SOUND_AFTER: Duration = Duration::from_secs(5)`.
- `overlay::emit_no_sound(app: &AppHandle, missing: bool, current: impl Fn() -> bool + Send + 'static)` : événement `no-sound`, même file et même contrôle que `emit_dictation_target`.
- `actions.rs` : dans le fil qui suit déjà l'icône de l'application (250 ms, `is_recording_readiness_current(generation)`) ; n'émet que sur un changement.
- `close_microphone` : un micro fermé en plein enregistrement compte comme en panne.

- [x] Tests, vus en échec d'abord : `heard_is_told_while_recording` (zéros → faux ; premier échantillon non nul, même rejeté par le détecteur → vrai, avant `finish`) ; `no_sound_is_missing_only_after_five_seconds` ; `a_failed_microphone_is_missing_at_once` (même après un premier son).
- [x] Code, puis toute la suite Rust. Commit `feat(audio): tell while recording that no sound comes in`.

### Lot 2 : la pastille
**Fichiers :** `src/overlay/RecordingOverlay.tsx`, `src/overlay/RecordingOverlay.css`, `src/i18n/locales/{en,fr}/translation.json` (`overlay.noSound`), `tests/overlay.spec.ts`.

- `overlay.noSound` : « Mic is silent », « Micro muet ». `role="alert"` sur ce seul élément.
- Remis à faux à chaque nouvelle dictée (`show-overlay` avec `recording` ou `streaming`).

- [x] Tests, vus en échec d'abord : l'alerte remplace l'onde et garde « Cancel » ; elle s'efface au retour du son ; elle reste visible avec le texte de la pastille masqué ; elle s'affiche en Live ; une nouvelle dictée n'hérite pas de l'alerte ; le texte n'est pas coupé, en anglais et en français.
- [x] Code, tests d'écran, `lint`, `check:translations`. Commit `feat(overlay): the pill says when no sound comes in`.

### Lot 3 : fin
- [x] Revue de l'ensemble de la branche, corrections, suivi des plans mis à jour.

**Bilan (24/12) :** terminé, publié en **0.3.13**. 1 056 tests Rust et 194 tests d'écran réussis ; restent en échec les 16 captures de la page Apparence, comme avant. Trois revues indépendantes (plan, moteur, ensemble) : fusionnable. Non couvert par un test : la boucle qui prévient la pastille et le changement de micro en pleine dictée. **Essai réel fait le 24/12 :** micro coupé dans Windows, alerte au bout de 5 s, effacée au retour du son. Le changement de micro en pleine dictée n'apparaît pas dans le journal de l'essai : à confirmer à l'usage.

## D. Écarté, avec la raison

| Partie de l'ancien plan | Raison |
|---|---|
| Fin de parole prolongée jusqu'à 300 ms (« dernier mot ») | **Vérifiée le 24/12, pas confirmée.** Sur 697 dictées dont le texte gardé est connu, le dernier mot est corrigé dans 1,6 % des cas, contre 1,3 % pour l'avant-avant-dernier ; un ou deux mots ajoutés juste après la fin : 2 cas sur 747. Le changement ralentirait environ une dictée sur trois, sans gain mesuré. À rouvrir si un dernier mot manque à l'usage |
| Diagnostic du son (bande étroite, saturation, voix faible) | Beaucoup de code, faux avertissements possibles |
| Micro gardé prêt | Ouverture médiane de 44 ms : rien à gagner |
| Micro perdu : bascule automatique | Le début est déjà transcrit ; l'alerte prévient tout de suite |
| Question à chaque nouveau micro, limite de 20 min, essai du micro | Aucun besoin constaté |

## E. À vérifier en revue

1. Micro à porte de bruit qui n'a encore rien laissé passer : l'alerte s'affiche pendant une longue réflexion, puis s'efface au premier mot. Accepté.
2. Arrêt ou annulation à la 5ᵉ seconde : aucune alerte sur la dictée suivante ni sur « Transcription… ».
3. Micro toujours ouvert : une panne survenue pendant la dictée est dite, une panne réparée avant ne l'est pas.
4. Démarrage de la dictée : aucun délai ajouté.
5. Weaver : même pastille, même alerte.

## F. Règles

Règles communes du suivi. Aucun test qui prend le clavier, le focus, le micro ou le presse-papiers. Tests lourds l'un après l'autre.
Essai réel : mettre le micro en **muet** dans Windows (ne pas le désactiver : ce serait une panne), lancer une dictée, attendre 5 s ; l'alerte apparaît. Le rétablir et parler : elle s'efface. Puis changer de micro dans les réglages en pleine dictée : l'alerte reste, et la fin affiche « Le micro ne répond plus ».
