# Plan 8 : vitesse, réduit à la mesure (2026-11-25 ; adapté le 2026-12-04 à la règle proportionnalité / zéro régression, relu par Codex Sol)

> Exécution native par Claude en autonomie ; Codex `gpt-6.2-sol`, raisonnement élevé, mode fast, lecture seule, relit la tâche puis la branche. Cases `- [ ]` pour le suivi.

Idées : H6 (mesure). **Durée : ½ jour**, revue comprise.
**Goal :** savoir, pour chaque dictée, où passe le temps entre le relâchement et le collage, succès et replis séparés, pour décider des prochains gains de vitesse sur des chiffres et non sur des hypothèses. **Aucun changement de comportement.**

La version du 25/11 et celle adaptée le matin du 04/12 sont dans l'historique git.

## Règle de décision (Gavri, 04/12)

Proportionnalité effort / apport : essentiel ou rapide → oui ; niche et coûteux → non. **Aucune régression, sur aucun point** : une décision qui demande trop d'effort pour éviter une régression est abandonnée. Appliquée avec la revue Codex du 04/12 : toutes les décisions qui changeaient un comportement sont retirées (partie G) ; reste la mesure.

## A. Aujourd'hui (code lu le 04/12, vérifié par Codex)

- **Mesures historiques** (journal du 24/11, 24 dictées, à la seconde près, donc ± 1 s sauf l'ASR) :

| Durée parlée | ASR Groq | De l'ASR au collage | Total |
|---|---|---|---|
| moins de 10 s (11 dictées) | 0,27 à 1,17 s | 0 à 1 s | 1 à 2 s |
| 10 à 30 s (7) | 0,48 à 1,03 s | 0 à 2 s | 1 à 3 s |
| plus de 30 s (6) | 1,00 à 2,46 s | 1 à 6 s | 2 à 8 s |

  « De l'ASR au collage » mêle reformulation, finition et collage : la part de la reformulation (estimée à 1 à 2 s) **reste une hypothèse**.
- **Déjà chronométré** : l'ASR cloud à son retour (`actions.rs:260`, journal « Speech API … transcribed … in »), le contexte au relâchement (`:1548`), l'attente totale relâchement → fin dans l'événement `TranscriptionCompleteEvent` (`:47`, sans ligne de journal). **Non chronométré** : la reformulation seule, le collage, et une ligne unique par dictée.

## B. Décision

| # | Décision |
|---|---|
| 1 | Une ligne de journal par dictée, en millisecondes, sans texte : `dictation timings: asr 430 ms (groq), rewrite 1100 ms (ok), paste 118 ms, total 1702 ms`. Chaque étape dit son issue (`ok`, `fallback`, `local`, `skipped`, `failed`) ; une étape absente s'écrit `-`. Les chronos existants sont réutilisés ; seuls la reformulation et le collage sont ajoutés. Le comportement ne change pas. |

## C. Global Constraints

- **Aucune régression** : rien ne change dans ce que fait une dictée ; seules des lectures d'horloge et une ligne de journal sont ajoutées.
- Journal sans texte : ni dictée, ni nom d'app, seulement des durées et des issues.
- **TDD** : la mise en forme de la ligne est une fonction pure, testée d'abord (rouge puis vert).
- Branche `perf/mesure` depuis `main` à jour, poussée à la fin (pas de fusion dans `main` sans ton accord). Tests : `cd src-tauri && cargo test --lib`. Formater seulement les fichiers touchés.

## D. Review Focus

1. Aucune ligne ne contient de texte dicté.
2. Une dictée annulée, vide ou en échec écrit une ligne cohérente (ou aucune), jamais une durée fausse.
3. Aucun changement de comportement (ordre des étapes, délais, annulation).

## E. Tâches

### Tâche 1 : la ligne de mesure
**Files :** `actions.rs` (`stop`, `process_transcription_output`, fil de collage).
**Produit :** `struct Timings { asr: Option<(Duration, &'static str)>, rewrite: Option<(Duration, &'static str)>, paste: Option<Duration>, total: Duration }` et `fn timings_line(&Timings) -> String`.
- [ ] Tests : `timings_line_holds_no_text`, `a_missing_step_is_a_dash`, `durations_are_in_ms`.
- [ ] Branchement : chronos posés autour de la reformulation et du collage ; une ligne `info!` à la fin d'une dictée collée ou en échec.
- [ ] Commit `chore(perf): one timings line per dictation`.

### Tâche 2 : revue et référence
- [ ] Revue Codex Sol (élevé, fast) de la branche ; corrections retenues, chacune avec un test rouge puis vert ; tests complets ; push de la branche.
- [ ] Après installation, une semaine de dictées normales : relire les lignes et écrire ici la répartition réelle (ASR, reformulation, collage), succès et replis séparés. Les prochains gains de vitesse se décident sur ces chiffres.

## F. Acceptation

| Cas | Attendu |
|---|---|
| dictée normale | une ligne avec les quatre durées |
| reformulation passée au secours | `rewrite … (fallback)` |
| ASR passé au modèle local | `asr … (local)` |
| dictée annulée | aucune ligne |
| tout le reste | comme en 0.3.8 |

## G. Retiré (règle du 04/12 et revue Codex du 04/12)

| Retiré | Pourquoi |
|---|---|
| **Sauter la reformulation d'une dictée courte et propre** | Même une dictée « propre » profite de la reformulation (mise en forme d'un mail, nom technique corrigé, ponctuation interne, préférences) ; une dictée sautée sortirait aussi du rappel des dictées et de la relance depuis l'historique. L'historique ne garde ni le texte brut ni le contexte de l'époque : impossible de prouver l'absence de régression. 13 des 58 dictées de 12 mots au plus voyaient leurs mots changer (section J, 26/11). |
| Délai ASR proportionnel à la durée parlée | Ne raccourcit rien, mais allonge l'attente quand une API est bloquée (jusqu'à ~56 s au lieu de ~40 s avant le modèle local avec un secours) : régression de l'attente en panne |
| Filtre des phrases inventées par Whisper | Une phrase entière (« Merci d'avoir regardé ») peut être une vraie dictée |
| Quota visible, notice à 80 %, `quota.json` | Coûteux pour peu d'apport : l'écran Modèles signale déjà un modèle à quota, qui passe à son secours (`at_quota`, ~5 min) ; l'ASR consommait ~2 % du quota Groq (estimation du 26/11) |
| Laboratoire de variantes de reformulation | ~100 appels de quota ; changer modèle ou consigne risque de dégrader les dictées |
| Reprise sur réponse vide | Déjà là quand le secours est identique au principal et que le budget le permet (plan 0) |
| Touche de collage tenue 10 ms au lieu de 100 | Gain de 90 ms, risque de collages manqués |
| Connexion ouverte à l'appui | Gain de 60 à 90 ms, nouveau risque sur l'envoi |
| Identifiant de session sur l'appel ASR, veille, course cloud / local, réessai sur un modèle frère | Niche ou coûteux ; l'annulation par génération et le secours ASR existent déjà |

Si un saut de reformulation revient un jour (sur la base des mesures), il devra rétablir `must_rewrite` (prévu par les plans 9 et 10) et garder le rappel et la relance de l'historique.
