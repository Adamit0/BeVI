# BeVI : test des lots de performance (pour l'IA du testeur)

Tu aides un testeur sur son PC Windows (portable RTX 5070 Ti). But : mesurer huit
interrupteurs de performance, un par un, et rendre un rapport. Tu lances, tu lis les
logs, tu compares. **Ne modifie pas le code, ne pousse rien, n'ouvre pas de PR.**
Garde les fichiers du jeu, les logs et les captures hors du dépôt.

Contexte mesuré chez ce testeur : 10-12 fps dans le monde, environ 100 ms par frame.
Le thread qui soumet passe 59-72 ms à préparer, la carte est occupée à 65 %, et le PC
n'avait que 386 Mo libres. C'est donc le processeur qui semble limiter, pas la carte.
Tous ces interrupteurs sont **éteints par défaut**. Aucun gain n'est encore mesuré.

## 1. Récupérer et vérifier l'exe

1. GitHub, dépôt `Adamit0/BeVI`, onglet Actions, workflow `Test build`, branche
   `test/dlss` : prends le run le plus récent dont le job `build` est vert. Télécharge
   l'artifact `bevi-dlss-test` (compte GitHub nécessaire) et décompresse-le dans un
   dossier neuf.
2. Vérifie que c'est le bon exe, depuis ce dossier :

```powershell
Get-Content SOURCE.txt
foreach ($s in 'REFRESH_KNOWN','REFRESH_SPLIT','CARD_PLAN_KEPT','WATCH_REGIONS',
               'UNDER_PARTS','CARD_COPY_JOIN','RELEASE_TABLE_HOLDS','STAGING_EVICT') {
  "$s : " + [bool](Select-String -Path target\diag\victory.exe -Pattern "VICTORY_$s" -SimpleMatch -Quiet)
}
```

S'il manque un nom (`False`), c'est sans doute un ancien exe : **arrête-toi et dis-le**.
Recopie la ligne de `SOURCE.txt` dans le rapport.

3. Copie dans ce dossier le `victory.toml` de l'installation habituelle s'il y en a un.

## 2. Règles de mesure

- **Toujours pareil :** même sauvegarde, même endroit, caméra immobile, même
  alimentation (secteur), mêmes programmes ouverts. Pas d'administrateur.
- **Sans DLSS ni Frame Generation**, sauf à l'étape 5.
- À chaque lancement, attends 2 minutes sur place, puis mesure 60 secondes.
- **Un seul interrupteur à la fois.** `play.ps1` efface les autres `VICTORY_*` de la
  fenêtre (sauf les chemins) : passe toujours par `-More`.
- Fais **la référence au début, au milieu et à la fin**. L'écart entre ces trois
  références est ton bruit. Un gain plus petit que ce bruit n'est pas un gain.
- Le premier lancement fabrique des caches : ne le compte pas.

Commande de base (PowerShell, dans le dossier décompressé). Le log va dans un fichier :

```powershell
New-Item -ItemType Directory -Force ..\logs-perf | Out-Null
scripts\play.ps1 -Exe <chemin de l'exécutable du jeu> -Nvidia *> ..\logs-perf\00-ref.log
```

Avec un interrupteur :

```powershell
scripts\play.ps1 -Exe <chemin> -Nvidia -More @{VICTORY_REFRESH_KNOWN='1'} *> ..\logs-perf\01-known.log
```

## 3. Les essais, dans cet ordre

| Essai | `-More` | Ce que ça doit faire | Preuve dans le log |
|---|---|---|---|
| 00 | rien (référence 1) | | |
| 01 | `@{VICTORY_REFRESH_KNOWN='1'}` | écarte plus tôt les rafraîchissements inutiles | `before any thread, VICTORY_REFRESH_KNOWN` : nombre > 0 |
| 02 | `@{VICTORY_REFRESH_SPLIT='1'}` | répartit mieux entre threads | `pieces cut for the threads (VICTORY_REFRESH_SPLIT is on)` : nombre > 0 |
| 03 | `@{VICTORY_CARD_PLAN_KEPT='1'}` | réutilise le plan précédent | `plans kept of` : premier nombre > 0 |
| 04 | `@{VICTORY_WATCH_REGIONS='1'}` | moins d'appels au noyau | `(VICTORY_WATCH_REGIONS: ... by region)` : dernier nombre > 0 |
| 05 | rien (référence 2) | | |
| 06 | `@{VICTORY_UNDER_PARTS='1'}` | compare moins d'octets | `4 KiB parts compared (VICTORY_UNDER_PARTS)` |
| 07 | `@{VICTORY_CARD_COPY_JOIN='1'}` | regroupe les copies voisines | `gaps of ... bytes joined` : nombre > 0 |
| 08 | `@{VICTORY_RELEASE_TABLE_HOLDS='1'}` | libère de la mémoire | `dynamic descriptor slots given back whose hold was let go` |
| 09 | `@{VICTORY_STAGING_EVICT='1'}` | libère de la mémoire | `empty staging blocks let go` |
| 10 | rien (référence 3) | | |

Si la preuve manque ou vaut 0, écris « **sans effet visible** » : l'essai ne dit rien
sur le gain. Pour 09, 0 peut être normal (aucun bloc vide à rendre).

**À surveiller de près, l'image :** 06 et 07 changent ce qui est comparé ou copié vers
la carte, et leur chemin allumé a été moins relu. 08 peut vider un descripteur encore
lu. Cherche des textures fausses, objets qui clignotent, géométrie cassée, ombres qui
sautent. Au moindre défaut : capture, puis refais une référence au même endroit. Si
le défaut y est aussi, il ne vient sans doute pas de l'interrupteur.

**En cas de plantage ou de `device removed` :** garde le log, note l'essai, passe au
suivant. Ne réessaie qu'une fois.

## 4. Quoi relever dans chaque log

Prends la **médiane** des lignes de la minute mesurée. Cherche :

- ` fps, ` : ligne `N fps, N ms/frame (N preparing: ...)`. Relève les trois nombres.
- `preparing per frame, the submitting thread:` : `asking the write watch`, `putting
  the title's bytes under flights' writes`, `refreshes`, `for copies in the card's
  memory`, `planning steps done on the card`.
- `the submission's one asking per frame:` : appels au noyau et ms.
- `memory:` : `MB private`, `the PC has N MB free`, `windows outside buffers N MB`.
- `staging of textures: N alive`. Avant, ce compteur affichait un nombre absurde
  (1844674407...). **Dis s'il est maintenant normal** : c'est une correction active
  par défaut, à vérifier sur la référence.
- Toute ligne `ERROR`, `panic` ou `device`.

```powershell
Select-String -Path ..\logs-perf\*.log -Pattern ' fps, ' | ForEach-Object { "$($_.Filename): $($_.Line)" } |
  Out-File ..\logs-perf\fps.txt
```

## 5. Essai final

Prends seulement les interrupteurs avec un **gain supérieur au bruit et aucun défaut
d'image**. Allume-les ensemble :

```powershell
scripts\play.ps1 -Exe <chemin> -Nvidia -More @{VICTORY_REFRESH_KNOWN='1'; VICTORY_REFRESH_SPLIT='1'} *> ..\logs-perf\11-ensemble.log
```

(Remplace par les bons noms.) Ensuite, **si Streamline est déjà installé**, refais le
même lancement avec `-Dlss quality`, puis `-Dlss quality -FrameGen`, pour vérifier que
rien ne casse. `docs\dlss-test.md` dit comment préparer Streamline.
Joue 10 minutes avec l'ensemble et note les saccades et les plantages.

## 6. Le rapport à rendre

Écris `rapport-perf.md`, en français :

1. `SOURCE.txt`, pilote NVIDIA, Windows, RAM totale et libre avant lancement.
2. Les trois références et le bruit entre elles.
3. Un tableau, une ligne par essai : fps, ms/frame, ms de préparation, Mo privés,
   Mo libres, preuve dans le log (oui / non / 0), défaut d'image, plantage.
4. Verdict par interrupteur : **gain**, **rien**, **pire**, ou **défaut**, avec l'écart en ms.
5. Le compteur `staging of textures` : normal ou non.
6. L'essai final : fps, stabilité, image.
7. Ce que tu n'as pas pu faire. N'invente aucun chiffre ; un essai raté est une réponse.

Joins les logs 00, 05, 10, 11 et ceux de tout essai avec un gain, un défaut ou un
plantage. **Ne trie pas les lignes des logs** : l'ordre compte. Avant l'envoi, retire
les noms d'utilisateur et les chemins personnels.
