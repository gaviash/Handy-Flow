# Plan 8 : vitesse, réduit à la mesure et au diagnostic de la reformulation (2026-11-25 ; adapté le 2026-12-04 à la règle proportionnalité / zéro régression, relu par Codex Sol)

> Exécution native par Claude en autonomie ; Codex `gpt-6.2-sol`, raisonnement élevé, mode fast, lecture seule, relit la tâche puis la branche. Cases `- [ ]` pour le suivi.

Idées : H6 (mesure). **Durée : ¾ de jour** (environ 6 h de code, tests et revue, puis 1 à 2 h d'analyse après une semaine).
**Goal :** savoir, pour chaque dictée, où passe le temps entre le relâchement et le collage, succès et replis séparés ; et **comprendre pourquoi la reformulation est longue** (réflexion du modèle, taille du message, attente du serveur, second essai, secours). Les prochains gains de vitesse se décident sur ces chiffres, pas sur des hypothèses. **Aucun changement de comportement.**

La version du 25/11 et celle adaptée le matin du 04/12 sont dans l'historique git.

## Règle de décision (Gavri, 04/12)

Proportionnalité effort / apport : essentiel ou rapide → oui ; niche et coûteux → non. **Aucune régression, sur aucun point** : une décision qui demande trop d'effort pour éviter une régression est abandonnée. Appliquée avec la revue Codex du 04/12 : toutes les décisions qui changeaient un comportement sont retirées (partie G, approuvé par Gavri le 04/12) ; restent la mesure et le diagnostic (demandé par Gavri le 04/12).

## A. Aujourd'hui (code lu le 04/12, vérifié par Codex)

- **Mesures historiques** (journal du 24/11, 24 dictées, à la seconde près, donc ± 1 s sauf l'ASR) :

| Durée parlée | ASR Groq | De l'ASR au collage | Total |
|---|---|---|---|
| moins de 10 s (11 dictées) | 0,27 à 1,17 s | 0 à 1 s | 1 à 2 s |
| 10 à 30 s (7) | 0,48 à 1,03 s | 0 à 2 s | 1 à 3 s |
| plus de 30 s (6) | 1,00 à 2,46 s | 1 à 6 s | 2 à 8 s |

  « De l'ASR au collage » mêle reformulation, finition et collage : la part de la reformulation (estimée à 1 à 2 s) **reste une hypothèse**.
- **Déjà chronométré** : l'ASR cloud à son retour (`actions.rs:260`, journal « Speech API … transcribed … in »), le contexte au relâchement (`:1548`), l'attente totale relâchement → fin dans l'événement `TranscriptionCompleteEvent` (`:47`, sans ligne de journal). **Non chronométré** : la reformulation seule, le collage, et une ligne unique par dictée.
- **Reformulation** (`post_process_transcription`, `actions.rs:759` ; `llm_client::chat_with_schema`, `llm_client.rs:543`) : un appel non diffusé (`stream: false`) ; niveau de réflexion envoyé selon le réglage (`rewrite_reasoning`, `actions.rs:464`) ; si le point d'accès refuse les champs de réflexion (400/422), **second appel** sans eux (`:630`) ; un bloc `<think>` rendu dans le texte est retiré (`strip_think_block`) ; secours sur échec ou refus (`ask_fallback`, `actions.rs:473`). Le journal ne dit que le statut HTTP en debug (`:621`). La réponse n'est lue que pour `choices` (`ChatCompletionResponse`, `:169`) : les jetons utilisés (`usage`) ne sont pas lus. Le message envoyé contient le contexte (`LlmContext`, `context/mod.rs:413` : texte autour du curseur, noms, termes, dictées passées, règles), selon les cases cochées.

## B. Décisions

| # | Décision |
|---|---|
| 1 | **Une ligne par dictée**, en millisecondes, sans texte : `dictation timings: context 40 ms, asr 430 ms (groq model#f2bccb78), rewrite 1100 ms (ok), paste 118 ms (ok), total 1702 ms`. `context` = préparation du contexte de la reformulation (`enriched_context` ; la construction du message compte dans `rewrite`) ; `total` part de la fin de l'enregistrement (après les 50 ms de grâce du push-to-talk) ; `paste` dit son issue (`ok`, `blocked`, `failed`), `-` si rien n'est collé (cible exclue, méthode « aucune ») ; chaque étape dit son issue (`ok`, `failed`, `unused`, `local`…) ; une étape absente s'écrit `-`. Écrite là où la dictée se termine (à côté de `emit_transcription_complete`). |
| 2 | **Une ligne par envoi au modèle de chat**, écrite par le client HTTP (`llm_client`), donc pour chaque tentative : appel principal, second essai sans champs de réflexion, modèle de réserve Groq, secours, transformations : `chat call: cloudflare model#c8b4fc2a reasoning=high sent system 2100 B, user 1500 B; headers 950 ms, body 40 ms; tokens in 1200 out 60 reasoning 400 → 200`. « headers » = jusqu'aux en-têtes de réponse (connexion, réseau, file du serveur et calcul mêlés) ; « body » = lecture et décodage du corps. Jetons lus de `usage` **de façon tolérante** (valeur absente, d'un autre type ou illisible → `-`, jamais une erreur) : OpenAI-compatible `prompt_tokens`, `completion_tokens`, `completion_tokens_details.reasoning_tokens` ; Anthropic `input_tokens`, `output_tokens`. Un 400/422 suivi d'un second essai écrit `→ 400 retry_without_reasoning` (son `body` = lecture du message d'erreur) ; une erreur réseau `→ network_error` ; un corps illisible `→ 200 unreadable` ; un envoi abandonné (délai, Échap) `→ abandoned after N ms`. Identifiant de fournisseur écrit seulement s'il a la forme d'un identifiant (`log_id`), sinon `other` ; un modèle n'est jamais écrit en clair, seulement son empreinte stable `model#xxxxxxxx` (FNV-1a, `log_target`), que le script d'analyse renomme pour les modèles connus. La réponse est lue une fois : elle se décode exactement comme avant, avec le même message d'erreur (`decode_reply`), et les jetons sont relus à part (`usage_of`), sans pouvoir la faire échouer. Un secours utilisé est déjà écrit par `Secours … used`. Pas d'identifiant de corrélation : les lignes d'une dictée se suivent dans le journal (le juge et le validateur appellent après la fin du suivi) ; une ligne d'un autre usage se reconnaît à son modèle et à sa taille de prompt système. |
| 3 | **Analyse** : après une semaine de dictées normales, un script hors dépôt ne lit que ces lignes de mesure (jamais le reste du journal) et écrit ici, chiffres à l'appui : la part de la reformulation dans l'attente ; le coût des seconds essais et du secours ; pour un même fournisseur et un même modèle, les **corrélations** entre la durée et la taille envoyée, les jetons de réflexion et l'attente jusqu'aux en-têtes. Pistes classées par la règle proportionnalité / zéro régression ; **aucune n'est appliquée dans ce plan**, chacune se décide avec toi. |

## C. Global Constraints

- **Aucune régression** : rien ne change dans ce que fait une dictée ; seules des lectures d'horloge, la lecture des jetons `usage` et des lignes de journal sont ajoutées.
- Journal sans texte : les nouvelles lignes n'écrivent que des durées, des tailles en octets, des nombres de jetons, des statuts HTTP, des identifiants de fournisseur et de modèle, et des issues ; jamais un corps de réponse ou d'erreur, une URL, une dictée, un contenu de contexte. La semaine de mesure se fait sur un build release (le journal debug d'un build de développement peut déjà contenir la dictée).
- **TDD** : la mise en forme des lignes et la lecture de `usage` sont des fonctions pures, testées d'abord (rouge puis vert).
- Branche `perf/mesure` depuis `main` à jour, poussée à la fin (pas de fusion dans `main` sans ton accord). Tests : `cd src-tauri && cargo test --lib`. Formater seulement les fichiers touchés.

## D. Review Focus

1. Aucune ligne ne contient de texte dicté.
2. Une dictée annulée, vide ou en échec écrit une ligne cohérente (ou aucune), jamais une durée fausse.
3. Aucun changement de comportement (ordre des étapes, délais, annulation, texte collé, secours).
4. Une réponse sans `usage`, ou avec des champs inconnus, se lit comme avant.

## E. Tâches

### Tâche 1 : la ligne par dictée
**Files :** `actions.rs` (`stop`, `transcribe_take` : source de l'ASR, fil de collage).
**Produit :** `struct Timings { context, asr, rewrite: Option<(Duration, String)>, paste: Option<Duration>, total: Duration }` (issue ou source en texte contrôlé) et `fn timings_line(&Timings) -> String`.
- [ ] Tests : `timings_line_has_every_step` ; `a_missing_step_is_a_dash`.
- [ ] Branchement : chronos autour de la préparation du contexte et de `process_transcription_output` ; source de l'ASR rendue par `transcribe_take` (`Take`) ; une ligne `info!` dans le fil de collage, à côté de `emit_transcription_complete` (collée, bloquée, en échec).
- [ ] Commit `chore(perf): one timings line per dictation`.

### Tâche 2 : une ligne par envoi au modèle de chat
**Files :** `llm_client.rs` (`chat_with_schema` et le chemin Anthropic : chronos, `usage` lu en `serde_json::Value` puis extrait, ligne).
**Produit :** `struct Usage { input, output, reasoning: Option<u64> }`, `fn usage_of(&Value) -> Usage` (tolérant), `fn chat_call_line(...) -> String`.
- [ ] Tests (d'abord) : `a_reply_parses_the_same_with_or_without_usage` (y compris des compteurs en chaîne) ; `usage_is_read_for_openai_and_anthropic` ; `chat_call_line_holds_no_text` ; `a_rejected_reasoning_retry_writes_two_lines` (serveur local de test existant).
- [ ] Commit `chore(perf): one line per chat call`.

### Tâche 3 : revue, référence et analyse
- [ ] Revue Codex Sol (élevé, fast) de la branche ; corrections retenues, chacune avec un test rouge puis vert ; tests complets ; push de la branche.
- [ ] Après installation, une semaine de dictées normales : script hors dépôt (`bench-speed/timings.py`, Python `-I`, sur une copie du journal ; écrit le 04/12, `--self-test` vert) ; écrire ici la répartition réelle (ASR, reformulation, collage), succès et replis séparés, et le diagnostic de la décision 3 avec ses pistes classées. Les prochains gains de vitesse se décident sur ces chiffres.

## F. Acceptation

| Cas | Attendu |
|---|---|
| dictée normale | une ligne avec les quatre durées |
| reformulation passée au secours | `rewrite … (fallback)` |
| ASR passé au modèle local | `asr … (local)` |
| dictée annulée | aucune ligne |
| reformulation | une ligne `chat call` par envoi, avec tailles, durées et jetons |
| point d'accès qui refuse la réflexion | deux lignes : `retry_without_reasoning`, puis l'issue du second appel |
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
