# MyChess

Jeu d'échecs multiplateforme écrit **100 % en Rust** avec [macroquad](https://macroquad.rs) :
Android, iOS, Windows, macOS (et Linux).

Sur ordinateur, MyChess démarre en **plein écran** au premier lancement.
Utilisez **F11** ou **Réglages → Affichage** pour passer en fenêtre et revenir
en plein écran. L'application mémorise ce choix. **Échap** ferme d'abord la
fenêtre de configuration ou d'entraînement si elle est ouverte.

- **Affichage 4K et Retina**. Dans **Réglages → Résolution de rendu**, choisissez
  **Native** pour utiliser tous les pixels disponibles. La taille de rendu
  s'affiche en pixels. Les options 75 % et 50 % réduisent la définition des
  textures sans changer la taille de la fenêtre.
- **Navigation**. Sur écran large, le menu se trouve à gauche, l'échiquier
  entre les deux joueurs et la feuille de partie à droite. Si la fenêtre
  rétrécit, les onglets passent au-dessus du panneau. En portrait, ils
  restent en bas de l'écran.
- **Partie**. Les coups des Blancs et des Noirs sont numérotés et présentés
  en deux colonnes. Cliquez sur un coup pour retrouver la position ou utilisez
  les commandes de lecture. Le volet Détails affiche la cadence, les joueurs
  et les statistiques du moteur en mode paysage.
- **Apparence**. Trois jeux de pièces (Classiques, Modernes, Staunton) et deux
  échiquiers (noyer et érable clair) sont proposés dans Réglages.

<details>
<summary>Captures de la version précédente</summary>

<img src="docs/desktop.png" width="600" alt="Ordinateur"> <img src="docs/mobile.png" width="210" alt="Mobile">

<img src="docs/erable-staunton.png" width="600" alt="Échiquier érable clair et pièces Staunton">

</details>

- **Parties enregistrées automatiquement** : chaque partie jouée est enregistrée
  au fil des coups, un fichier PGN par partie, dans `Documents/MyChess/parties`
  (stockage privé de l'app sur Android et iOS), avec son type dans le tag
  `MyChessMode` : contre l'ordinateur, deux joueurs, en ligne sur FICS ou sur
  Lichess. L'onglet Historique (Archives en mode compact) permet de filtrer les
  parties par type et de les rouvrir pour les rejouer ou les analyser. L'analyse
  (notes /100, classement des coups, moteur) est gardée à côté d'elle
  (`.analyse`) : elle réapparaît sans relancer le moteur, et la liste affiche
  la note de précision de chaque joueur. Une partie pas encore analysée
  s'analyse depuis la liste (bouton « Analyser », en arrière-plan, plusieurs à
  la fois), et « Analyser » dans l'historique FICS ou Lichess range la partie
  dans l'historique local avec son analyse.
- **Préférences conservées** entre deux lancements dans
  `Documents/MyChess/reglages.txt` : pièces, échiquier, résolution, adversaire,
  cadence, série, couleur, threads, NNUE, filtres et offres en ligne, moteur et
  profondeur d'analyse.
- Toutes les règles : coups légaux, roque, prise en passant, promotion (au choix),
  échec, mat, pat, règle des 50 coups, triple répétition, matériel insuffisant.
- 10 adversaires avec leur personnalité et leur portrait, de Léo (≈ 600 Elo) à
  L'Oracle (le moteur à pleine puissance, ≈ 2800 contre Stockfish).
- **Mode tournoi** : séries de 1 à 10 parties contre un personnage ou contre
  Stockfish (de 2400 Elo à pleine puissance), couleurs alternées, score
  (gains, nulles, défaites) mis à jour après chaque partie.
- **Match moteur contre moteur** : MyChess joue seul contre Stockfish (bridé de
  2400 à 3190 Elo ou à pleine puissance) ou contre un personnage, la série
  s'enchaîne automatiquement et chaque partie est enregistrée en PGN.
- Pendules : cadences standard et Fischer (incrément), de 1 min à 30 min, ou
  cadence personnalisée (temps initial + incrément par coup).
- Moteur multi-thread (Lazy SMP), nombre de threads réglable, vitesse de calcul
  (positions/s), threads et profondeur affichés discrètement.
- **Analyse de partie** (inspirée de la « Game Review » de chess.com) : MyChess ou
  Stockfish analyse toute la partie, chaque joueur reçoit une note sur 100
  (100 = partie parfaite), chaque coup est classé (brillant, meilleur coup,
  excellent, bon, théorie, imprécision, erreur, occasion manquée, gaffe) avec une
  explication des erreurs et une flèche vers le meilleur coup.
- **Stockfish 19 intégré** à l'application sur toutes les plateformes : rien à
  installer.
- Revue de la partie coup par coup, sauvegarde PGN de la partie et de toute la série.
- Mode 2 joueurs sur le même appareil, choix de la couleur, annulation de coup,
  rotation du plateau, historique des coups en notation algébrique.
- Jeu au clic ou au glisser-déposer, souris comme tactile, avec animation des coups.
  Mise en page adaptée au portrait (téléphone) et au paysage (ordinateur, tablette).
- Échiquier en marqueterie (érable et noyer, cadre acajou) généré par le code à la
  taille exacte de l'écran, pièces vectorielles (SVG) rendues nettes à toute taille
  avec [resvg](https://github.com/linebender/resvg), deux jeux de pièces au choix.
- Notation des coups en français (R, D, T, F, C), pièces prises et avantage matériel.

## Architecture

```
MyChess/
├── engine/            crate `chess-engine` : Rust pur, aucune dépendance
│   ├── src/types.rs     couleurs, pièces, cases, coups
│   ├── src/position.rs  plateau, FEN, génération des coups, attaques
│   ├── src/game.rs      partie : historique, fin de partie, annulation, SAN
│   ├── src/eval.rs      évaluation (PeSTO + structure de pions, mobilité, roi...)
│   ├── src/search.rs    recherche PVS multi-thread (Lazy SMP), table de transposition
│   ├── src/book.rs      livre d'ouvertures
│   ├── src/ai.rs        niveaux de force des adversaires
│   ├── src/bin/mychess-uci.rs  le moteur en programme UCI
│   ├── examples/match.rs       matchs contre Stockfish pour mesurer l'Elo
│   └── tests/           tests (perft de référence, règles spéciales, IA)
├── src/               application macroquad
│   ├── main.rs          entrées, rendu, boucle de jeu
│   ├── layout.rs        disposition des menus, des joueurs et du plateau
│   ├── panel.rs         panneau à onglets : barre d'outils, coups, navigation, réglages
│   ├── icons.rs         icônes dessinées (barre d'outils, boutons) et infobulles
│   ├── assets.rs        polices et pièces SVG embarquées, rendu resvg
│   ├── wood.rs          textures bois procédurales (plateau, cadre, fond)
│   └── ui.rs            panneaux arrondis, ombres, textes, boutons
├── assets/            polices (Cinzel, Lato) et pièces SVG, avec leurs licences
└── ios/               Info.plist et script de build iOS
```

Le moteur ne connaît pas macroquad : on peut le tester seul, ou le réutiliser
avec une autre interface.

## Lancer sur ordinateur

Prérequis : [Rust](https://rustup.rs) (stable).

```bash
cargo run --release
```

Utilisez `F11` pour basculer entre les deux modes d'affichage et `Échap` pour
quitter le plein écran. `U` ou `Retour arrière` annule le dernier coup, `F`
tourne le plateau, `P` change le jeu de pièces et `S` enregistre le PGN.
Les touches `←`, `→`, `Début` et `Fin` permettent de parcourir la partie.

Pour démarrer depuis une position précise (pratique pour déboguer) :

```bash
MYCHESS_FEN="4k3/P7/8/8/8/8/8/4K3 w - - 0 1" cargo run --release
```

Sous Linux, il faut les bibliothèques système :
`sudo apt install libx11-dev libxi-dev libgl1-mesa-dev libasound2-dev`.

### Windows

`cargo build --release` produit `target\release\mychess.exe`, autonome.

### macOS

`cargo build --release` produit `target/release/mychess`. Pour créer l'application
universelle `build-apple/MyChess.app` (Apple Silicon et Intel) avec le réseau
Stockfish et son icône, utilisez le script du projet sur un Mac avec Xcode.

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
./ci/apple-package.sh macos
```

Le script crée aussi l'archive `dist/MyChess-macos-universal.zip`.

## Mode tournoi et Stockfish

« Nouvelle partie → Contre l’ordinateur » ouvre le choix de l'adversaire, puis de la cadence, du nombre
de parties, de vos pièces pour la première partie (elles alternent ensuite) et
du nombre de threads de calcul.

**Stockfish 19** est compilé dans MyChess (dossier `stockfish/`) : il n'y a
aucun programme à télécharger ni à placer à côté de l'application, sur
ordinateur comme sur mobile. Stockfish est sous licence GPL v3 : les versions
de MyChess qui l'intègrent sont distribuées sous GPL v3 (voir
[LICENCES.md](LICENCES.md)). `cargo build --release --no-default-features`
construit MyChess sans Stockfish ; sur ordinateur, cette version peut encore
utiliser un exécutable Stockfish placé à côté de l'app ou indiqué dans
`MYCHESS_STOCKFISH`.

Le réseau NNUE de Stockfish (≈ 100 Mo) n'est pas dans git :
`tools/fetch-stockfish-net.sh` (ou le premier `cargo build`) le télécharge une
fois. Il est compilé dans l'exécutable sous Linux et Windows, et rangé une seule
fois dans le bundle macOS/iOS et dans les assets de l'APK Android.

Dans « Face à lui », choisissez **MyChess (notre moteur)** pour un match moteur
contre moteur : MyChess joue à pleine puissance avec les threads choisis, les
deux moteurs partagent le même livre d'ouvertures, l'évaluation, la profondeur,
la vitesse et le nombre de positions de chacun s'affichent en direct, et la
partie suivante démarre seule. « Prendre la main » rend la partie en cours au
joueur.

Les forces proposées vont de 2400 à 3190 Elo (`UCI_LimitStrength`, un thread)
jusqu'à la pleine puissance (tous les threads choisis).

Les parties sont enregistrées en PGN dans `Documents/MyChess` : un fichier par
partie et un fichier avec toute la série.

## Jouer en ligne (FICS)

L'onglet **En ligne** joue sur [FICS](https://www.freechess.org), le serveur
d'échecs gratuit (freechess.org, port 5000) :

- connexion avec un compte (le mot de passe n'est mémorisé que si on le demande :
  trousseau macOS/iOS, Gestionnaire d'identification Windows ; fichier privé
  ailleurs) ou en invité ; **Timeseal 2** (implémentation originale,
  `src/fics.rs`) pour que la pendule ne compte pas le temps de transit ;
- liste des offres en direct, filtrée (cadence, classée/amicale, Elo min/max,
  échecs classiques seuls, sans ordinateurs) ; un clic accepte l'offre ;
- création d'offres (cadence, classée, couleur, Elo de l'adversaire) et défis ;
- partie avec pendules du serveur, coup anticipé (premove), propositions de
  nulle / reprise / annulation, abandon, revanche, messages de l'adversaire ;
- parties en cours à observer, historique, journal et fiche d'un joueur ;
  une partie de l'historique se charge dans l'analyse (note sur 100) ;
- chat (tell, canaux) et console pour n'importe quelle commande FICS ;
- option « MyChess joue pour moi » : selon les règles de FICS, un programme ne
  doit jouer que sur un compte « ordinateur » (titre C) demandé aux administrateurs.

Pour développer sans réseau : `MYCHESS_FICS_HOST=127.0.0.1:5055` vise un serveur
de test local, `MYCHESS_FICS_AUTO=guest` s'y connecte au démarrage.

## Jouer en ligne (Lichess)

Le même onglet **En ligne** propose aussi [Lichess](https://lichess.org) (choix
« Lichess » / « FICS » en haut de l'écran de connexion), avec les mêmes pages :

- connexion **par le navigateur** (OAuth PKCE, sur ordinateur : MyChess ne voit
  jamais le mot de passe) ou avec un **jeton personnel** (bouton « Créer un
  jeton », droits `board:play bot:play challenge:read challenge:write msg:write`),
  mémorisé comme le mot de passe FICS si on le demande ; ou sans compte pour
  observer et consulter ;
- **comptes mémorisés** (Lichess et FICS) : un bouton par compte pour se
  connecter en un clic, « × » pour l'oublier (jeton ou mot de passe effacé) ;
  le formulaire (jeton, mot de passe) reste replié derrière « Ajouter un
  compte ». Les noms sont dans `profiles.txt`, les secrets dans le stockage
  sécurisé ;
- **Défis** reçus, filtrés comme les offres FICS (cadence, classée/amicale, Elo,
  échecs classiques seuls, sans BOT) ; un clic accepte. Lichess ne publie pas
  la liste de ses offres : on cherche un adversaire depuis « Créer » ;
- **Créer** : recherche d'un adversaire (cadence, classée, couleur, Elo), défi à
  un joueur, partie contre l'IA de Lichess (niveaux 1 à 8) ;
- partie avec la Board API : pendules, premove, nulle, reprise, annulation,
  abandon, revanche, réclamer la victoire si l'adversaire part, chat de partie ;
- **En cours** : vos parties en cours (à reprendre) et Lichess TV à observer,
  ou la partie d'un joueur ; **Historique** (50 dernières parties, chargées dans
  l'analyse) et **Fiche** d'un joueur ; messages privés ; **Console** pour
  appeler l'API (`GET /api/user/pseudo`, `POST /api/… a=1&b=2`) ;
- « MyChess joue pour moi » : interdit sur un compte normal par Lichess, il
  faut un **compte BOT** (Bot API). « Passer en BOT… » convertit un compte qui
  n'a jamais joué (irréversible, deux clics) ; sur un compte BOT, MyChess joue.

Pour développer sans réseau : `python3 tools/fake_lichess.py 8088` lance un faux
Lichess ; `MYCHESS_LICHESS_URL=http://127.0.0.1:8088 MYCHESS_LICHESS_AUTO=lip_test`
s'y connecte au démarrage (`MYCHESS_ONLINE_VIEW=create|games|history…` choisit la
page). Le test `cargo test --bin mychess fake_server -- --ignored` joue une partie
complète contre ce serveur (défi, coups, nulle, historique, TV, OAuth).

## Analyse de partie

![Analyse](docs/review.png)

À la fin d'une partie (bouton **Analyser** de la carte de fin, ou **Analyser la
partie** dans le panneau), choisissez le moteur d'analyse (**MyChess** ou
**Stockfish 19**) et la profondeur (rapide, normale, approfondie). Chaque
position est analysée en arrière-plan, puis :

- chaque joueur reçoit une **note de précision sur 100** : chaque coup est jugé
  sur la chance de gain qu'il laisse échapper par rapport au meilleur coup
  (méthode des sites d'échecs en ligne), une gaffe pesant plus qu'une moyenne ;
- chaque coup reçoit une **classe** (Brillant, Meilleur coup, Excellent, Bon
  coup, Théorie, Imprécision, Erreur, Occasion manquée, Gaffe), affichée sur
  l'échiquier, avec le décompte par joueur ;
- les erreurs sont **expliquées** (pièce laissée en prise, mat manqué ou
  permis, matériel à gagner, réponse de l'adversaire) et le **meilleur coup**
  est indiqué par une flèche verte ;
- la courbe d'évaluation permet d'aller directement à un moment de la partie,
  et « Erreur suivante » saute d'une erreur à l'autre.

## Entraînement NNUE (sur ordinateur)

MyChess peut apprendre sa propre évaluation, un petit réseau de neurones
(NNUE : 768 entrées → 256 neurones → 1 sortie), en jouant contre lui-même sur
votre ordinateur. Aucune donnée ni réseau de Stockfish n'est utilisé.

![Entraînement](docs/training.png)

- Bouton **Entraînement NNUE…** : choisissez le nombre de threads, puis
  **Démarrer**. L'entraînement continue quand l'écran est fermé et s'arrête
  avec **Mettre en pause** ou en quittant l'application.
- Le cycle : des parties contre lui-même (6000 nœuds par coup) jusqu'à
  2 millions de nouvelles positions, puis un apprentissage (12 époques pour la
  première génération, 4 ensuite) sur les 20 millions de positions les plus
  récentes. Chaque apprentissage produit une nouvelle génération du réseau.
  À partir de la génération 5, les parties sont jouées avec le réseau.
- L'écran affiche les positions générées pendant la session, le total depuis
  le début, la vitesse, la génération et la perte de validation.
- Tout est gardé dans `Documents/MyChess/nnue` : `data.bin` (positions,
  32 octets chacune), `checkpoint.bin` (poids et état de l'optimiseur),
  `mychess.nnue` (dernier réseau), `generations/gen-NNNN.nnue`, `total.txt`
  et `journal.txt`. On peut quitter et reprendre le lendemain sans rien perdre ;
  un apprentissage interrompu recommence à la reprise.
- Dans **Nouvelle partie → Configurer une série**, quand MyChess joue à pleine puissance (match
  moteur contre moteur, ou le personnage le plus fort), **Évaluation de
  MyChess** propose *Classique* ou *NNUE (génération N)*. Un nouveau réseau
  terminé pendant que l'on joue est pris dès la partie suivante.

Les premières générations jouent moins bien que l'évaluation classique (un
réseau entraîné sur 333 000 positions perd toutes ses parties contre elle) : il
faut en général plusieurs dizaines de millions de positions pour la dépasser.

Les mêmes étapes existent en ligne de commande :

```sh
cargo run -p chess-engine --release --example datagen -- --out data.bin --positions 2000000 --threads 8
cargo run -p chess-engine --release --example train -- --data data.bin --out mychess.nnue --checkpoint ckpt.bin
```

Le moteur UCI accepte un réseau avec les options `EvalFile` et `UseNNUE`.

## Force du moteur

Mesurée avec `engine/examples/match.rs` contre Stockfish 16 bridé
(`UCI_LimitStrength`), 60 parties à 60 s + 0,6 s par coup, un thread :

| Adversaire | Résultat | Elo estimé |
|---|---|---|
| Stockfish 2400 | +51 =4 −5 (88 %) | ≈ 2750 |
| Stockfish 2800 | +18 =8 −14 (55 %) | ≈ 2835 |

Ces Elo sont ceux de l'échelle de Stockfish bridé, plus généreuse que l'Elo
FIDE. Les personnages sont calibrés de la même façon (matchs de 32 parties).

Multi-thread (Lazy SMP), mesuré avec `THREADS=4 cargo run -p chess-engine
--release --example bench` sur 4 cœurs : 3,6 à 3,9 fois plus de positions par
seconde et 1 à 3 coups de profondeur en plus à temps égal.
En match (30 parties à 10 s + 0,1 s), 4 threads contre 1 : +15 =13 −2,
soit environ **+160 Elo** (marge à 95 % : +75 à +270).

## Tests

```bash
cargo test -p chess-engine --release
```

Les tests *perft* comparent le nombre de positions atteignables avec les valeurs
de référence de [chessprogramming.org](https://www.chessprogramming.org/Perft_Results)
(position initiale, « Kiwipete », positions 3, 4 et 5). Ils valident roque, prise
en passant, promotions, clouages et échecs à la découverte d'un seul coup.

## Android

Le plus simple : la CI (agent du VPS) construit l'APK à chaque push (artefact
`mychess-android` de l'onglet *Actions*). Il cible Android 15 (SDK 35), sinon
Google Play Protect bloque l'installation.

Pour le construire soi-même, avec le SDK Android (plateforme 35, build-tools 35)
et le NDK installés, on utilise [cargo-quad-apk](https://github.com/not-fl3/cargo-quad-apk) :

```bash
rustup target add armv7-linux-androideabi aarch64-linux-android x86_64-linux-android
cargo install --locked --git https://github.com/not-fl3/cargo-quad-apk
export ANDROID_HOME=~/Android/Sdk          # chemin du SDK
export NDK_HOME=$ANDROID_HOME/ndk/<version>  # chemin du NDK
export PATH=$ANDROID_HOME/build-tools/35.0.0:$PATH
cargo quad-apk build --release
```

L'APK est dans `target/android-artifacts/release/apk/`. Pour l'installer sur un
téléphone branché en USB (mode développeur activé) :

```bash
adb install -r target/android-artifacts/release/apk/mychess.apk
```

Le nom du paquet, le libellé, les versions d'Android et l'orientation (portrait)
se règlent dans `[package.metadata.android]` du `Cargo.toml`. Pour publier sur le
Play Store il faudra signer l'APK avec votre propre clé.

## iOS

La compilation iOS demande un **Mac avec Xcode** (et les outils en ligne de commande :
`xcode-select --install`).

### Simulateur

1. Ouvrez un simulateur : `open -a Simulator`.
2. Lancez :

   ```bash
   ./ios/build_ios.sh sim
   ```

   Le script ajoute la cible Rust, compile, crée `ios/build/MyChess.app`,
   l'installe sur le simulateur démarré et lance l'app.

### iPhone / iPad réel

1. Il faut un compte Apple Developer (le compte gratuit suffit pour tester sur son
   propre appareil, avec un profil valable 7 jours).
2. Dans Xcode, créez un projet vide avec l'identifiant `com.claziosi.mychess` et
   lancez-le une fois sur l'appareil : Xcode génère le profil de provisionnement.
   Copiez ce fichier en `ios/embedded.mobileprovision` (on le trouve dans
   `~/Library/Developer/Xcode/UserData/Provisioning Profiles/`).
3. Trouvez votre identité de signature : `security find-identity -v -p codesigning`.
4. Compilez et signez :

   ```bash
   IOS_SIGN_IDENTITY="Apple Development: Votre Nom (TEAMID)" ./ios/build_ios.sh device
   ```

5. Installez avec [ios-deploy](https://github.com/ios-control/ios-deploy)
   (`brew install ios-deploy`) : `ios-deploy --bundle ios/build/MyChess.app`.

Pour l'App Store, il faudra aussi des icônes et passer par Xcode/Transporter.

## Intégration continue

`.github/workflows/ci.yml` n'utilise aucun runner hébergé par GitHub, seulement
des agents auto-hébergés :

- **agent du VPS** (`self-hosted`, `Linux`) : format + clippy + tests du moteur,
  build Linux, build Windows (compilation croisée MinGW, `x86_64-pc-windows-gnu`)
  et APK Android (SDK 35, NDK, cargo-quad-apk). `ci/selfhosted-linux-deps.sh`
  installe les paquets manquants (il faut être root ou avoir `sudo` sans mot de passe) ;
- **agent du MacBook** (`self-hosted`, `macOS`, Xcode installé) : `MyChess.app`
  universelle pour macOS et app iOS (appareil sans signature + simulateur), via
  `ci/apple-package.sh`.

Elle ne démarre **qu'à la main** (*Actions > CI > Run workflow*, ou l'API
`workflow_dispatch`), jamais sur un push, un tag ou une pull request. Le choix
`platforms` vaut `toutes`, `macos` ou `windows` ; chaque exécution publie une
*release* GitHub avec un fichier par plate-forme construite.

## Crédits

- Pièces « Classiques » (fantasy) et « Modernes » (spatial) : Maurizio Monge,
  [chess-art](https://github.com/maurimo/chess-art), licence MIT
  (`assets/pieces/LICENSE-MIT-Maurizio-Monge.txt`). Couleurs retouchées en ivoire et ébène.
- Pièces « Staunton » : jeu Chessnut d'Alexis Luengas,
  [chessnut-pieces](https://github.com/LexLuengas/chessnut-pieces), licence Apache 2.0
  (`assets/pieces/LICENSE-Apache-2.0-Chessnut.txt`). Modification : blancs teintés ivoire.
- Icônes de la barre d'outils : dessinées par le programme (`src/icons.rs`).
- Protocole Timeseal de FICS (clé publique d'Henrik Gram) : réimplémenté à partir de
  sa description ; mot de passe via la bibliothèque [keyring](https://crates.io/crates/keyring)
  (MIT ou Apache 2.0).
- Polices [Cinzel](https://fonts.google.com/specimen/Cinzel) (Natanael Gama) et
  [Lato](https://fonts.google.com/specimen/Lato) (Łukasz Dziedzic) : SIL Open Font License
  (`assets/fonts/`).
