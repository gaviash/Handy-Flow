# Plan 8 : vitesse, réduit à la mesure et au diagnostic de la reformulation (2026-11-25 ; adapté le 2026-12-04 à la règle proportionnalité / zéro régression, relu par Codex Sol)

> Exécution native par Claude en autonomie ; Codex `gpt-6.2-sol`, raisonnement élevé, mode fast, lecture seule, relit la tâche puis la branche. Cases `- [ ]` pour le suivi.

Idées : H6 (mesure). **Durée : ¾ de jour** (environ 6 h de code, tests et revue, puis 1 à 2 h d'analyse après une semaine).
**Goal :** savoir, pour chaque dictée, où passe le temps entre le relâchement et le collage, succès et replis séparés ; et **comprendre pourquoi la reformulation est longue** (réflexion du modèle, taille du message, attente du serveur, second essai, secours). Les prochains gains de vitesse se décident sur ces chiffres, pas sur des hypothèses. **Aucun changement de comportement.**

> **État au 24/12 : mesure codée, publiée et installée (0.3.10). En attente d'assez de mesures pour agir** : au moins une semaine de dictées normales (environ 240 à ton rythme), donc à partir du 31/12. Rien d'autre à faire d'ici là. Voir la partie H : ce qui a été fait, et comment lire les chiffres.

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
| 1 | **Une ligne par dictée**, en millisecondes, sans texte : `dictation timings: context 40 ms, asr 430 ms (groq whisper-large-v3-turbo), rewrite 1100 ms (ok), paste 118 ms, total 1702 ms`. `context` = préparation du contexte de la reformulation (`enriched_context` et construction du message) ; chaque étape dit son issue (`ok`, `failed`, `unused`, `local`…) ; une étape absente s'écrit `-`. Écrite là où la dictée se termine (à côté de `emit_transcription_complete`). |
| 2 | **Une ligne par envoi au modèle de chat**, écrite par le client HTTP (`llm_client`), donc pour chaque tentative : appel principal, second essai sans champs de réflexion, modèle de réserve Groq, secours, transformations : `chat call: cloudflare @cf/google/gemma-4-26b-a4b-it reasoning=high sent system 2100 B, user 1500 B; headers 950 ms, body 40 ms; tokens in 1200 out 60 reasoning 400 → 200`. « headers » = jusqu'aux en-têtes de réponse (connexion, réseau, file du serveur et calcul mêlés) ; « body » = lecture et décodage du corps. Jetons lus de `usage` **de façon tolérante** (valeur absente, d'un autre type ou illisible → `-`, jamais une erreur) : OpenAI-compatible `prompt_tokens`, `completion_tokens`, `completion_tokens_details.reasoning_tokens` ; Anthropic `input_tokens`, `output_tokens`. Un 400/422 suivi d'un second essai écrit `body -` et `→ 400 retry_without_reasoning`. Pas d'identifiant de corrélation : les lignes d'une dictée se suivent dans le journal (le juge et le validateur appellent après la fin du suivi) ; une ligne d'un autre usage se reconnaît à son modèle et à sa taille de prompt système. |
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
- [x] Tests : `timings_line_has_every_step` ; `a_missing_step_is_a_dash`.
- [x] Branchement : chronos autour de la préparation du contexte et de `process_transcription_output` ; source de l'ASR rendue par `transcribe_take` (`Take`) ; une ligne `info!` dans le fil de collage, à côté de `emit_transcription_complete` (collée, bloquée, en échec).
- [x] Commit `chore(perf): one timings line per dictation`.

### Tâche 2 : une ligne par envoi au modèle de chat
**Files :** `llm_client.rs` (`chat_with_schema` et le chemin Anthropic : chronos, `usage` lu en `serde_json::Value` puis extrait, ligne).
**Produit :** `struct Usage { input, output, reasoning: Option<u64> }`, `fn usage_of(&Value) -> Usage` (tolérant), `fn chat_call_line(...) -> String`.
- [x] Tests (d'abord) : `a_reply_parses_the_same_with_or_without_usage` (y compris des compteurs en chaîne) ; `usage_is_read_for_openai_and_anthropic` ; `chat_call_line_holds_no_text` ; `a_rejected_reasoning_retry_writes_two_lines` (serveur local de test existant).
- [x] Commit `chore(perf): one line per chat call`.

### Tâche 3 : revue, référence et analyse
- [x] Revue Codex Sol (élevé, fast) de la branche ; corrections retenues, chacune avec un test rouge puis vert ; tests complets ; push de la branche.
- [ ] **En attente des mesures.** Après installation, une semaine de dictées normales : script hors dépôt (`bench-speed/timings.py`, Python `-I`, sur une copie du journal) ; écrire ici la répartition réelle (ASR, reformulation, collage), succès et replis séparés, et le diagnostic de la décision 3 avec ses pistes classées. Les prochains gains de vitesse se décident sur ces chiffres.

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

## H. Exécution (24/12) et suite

**Fait** : tâches 1 et 2, tests écrits avant le code, 858 tests Rust (848 avant). Trois passages de Codex Sol, le dernier « fusionnable ». Fusionné dans `main` (`46ca4397`), release `flow-v0.3.10`, installée dans `Desktop\Handy Flow` le 24/12 à 13 h 21. Démarrage sans nouvelle erreur, première ligne `chat call` réelle écrite. Sauvegarde avant : `backups/handy-flow-20261224-132137/`. **Retour à la 0.3.9** : fermer Handy Flow, recopier l'exe depuis cette sauvegarde.

**Une première version existait déjà** : codée le 04/12 et poussée sur la branche distante `perf/mesure`, jamais fusionnée ni installée, donc aucune mesure n'a été prise entre le 04 et le 24/12. Trouvée seulement après avoir recodé (le dépôt local ne récupère que `main`). Comparée ligne à ligne : même mesure. Version du 24/12 gardée, car elle distingue les secours, donne la durée parlée et agrandit le journal ; l'ancienne écrivait une empreinte à la place du nom du modèle, que le journal donnait déjà en clair ailleurs. L'ancienne branche distante est intacte.

**Les deux lignes, telles qu'écrites** (journal `Data\logs\handy.log`) :

```
dictation timings: audio 12.3 s, start 140 ms, context 40 ms (ok), asr 430 ms (groq whisper-large-v3), rewrite 1100 ms (ok), paste 118 ms (ok), total 1842 ms
chat call: anthropic claude-haiku-5-5 reasoning=- sent system 2100 B, user 1500 B; headers 950 ms, body 40 ms; tokens in 1200 out 60 reasoning - → 200
```

| Champ | Sens |
|---|---|
| `audio` | durée envoyée à l'ASR (une prise de moins d'une seconde est complétée à 1,25 s) |
| `start` | du relâchement à l'appel ASR : fin de la capture, vérification de confidentialité, attente de l'écran |
| `context` | attente de la lecture du champ et contexte de la reformulation ; `unused` : aucun contexte |
| `asr` | modèle qui a transcrit ; `, fallback` : le secours, ou le modèle local après un échec de l'API (l'échec est compté dans la durée) |
| `rewrite` | `ok`, `fallback`, `failed`, `rejected`, `skipped`, `instruction` ; `-` : pas demandée |
| `paste` | `ok`, `blocked`, `failed` ; `-` : app exclue |
| total moins la somme | vérification du WAV, historique, script de sortie (`other` dans le script d'analyse) |

Un appel abandonné à l'échéance ou sans réponse a aussi sa ligne : `→ - abandoned after 5000 ms`, `→ - no_response after 80 ms`.

**Écarts au plan, décidés en codant**
- `audio` et `start` ajoutés : sans eux, les étapes ne font pas le total et on ne compare pas par durée parlée. Le collage dit aussi son issue.
- Journal agrandi de 500 Ko à **10 Mo** : il s'efface en entier quand il est plein, soit toutes les 40 dictées environ ; une dictée y prend environ 12 Ko, donc 10 Mo en gardent environ 800.
- Trouvé en revue et corrigé avant publication : un champ `usage` en double dans une réponse aurait fait échouer la reformulation. La réponse est lue comme avant, les jetons à part.
- Laissé (niche) : une relance depuis l'historique pendant une dictée peut mêler ses lignes ; la méthode de collage « aucune » s'écrit `paste (ok)`.

**Suite, à partir du 31/12**
1. Lancer `python -I bench-speed\timings.py` depuis `handy_remastered\` (hors dépôt ; travaille sur une copie, ne lit que ces deux lignes).
2. Écrire ici les chiffres et le diagnostic (décision 3). La reformulation passe maintenant par Claude Haiku 5.5, plus par Gemma : l'analyse porte sur le modèle utilisé.
3. Classer les pistes et les décider avec Gavri. **Aucune n'est appliquée avant.**

**Piste ajoutée le 24/12 (venue du plan 14) : raccourcir l'appui sur Ctrl+V.** `CHORD_HOLD_MS` (`paste_tx/mod.rs`) garde les touches enfoncées 100 ms. Le collage prend 118 ms sur un total de 2,0 s (médianes de 120 dictées), et le journal montre des lectures du presse-papiers 3 ms après l'appui : jusqu'à 0,1 s à gagner. Risque : certaines applications ratent un appui trop court, raison du réglage actuel. À essayer application par application avant tout changement.

Premier indice avant la mesure (7 dictées des 23 et 24/12, reformulation à la seconde près) : ASR 0,65 s, reformulation environ 2 s, 3 s au plus.
