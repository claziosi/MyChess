# Distribuer l'APK Android avec Firebase App Distribution

La CI (`ci.yml`, lancée à la main) peut envoyer l'APK aux testeurs Firebase :
Actions > CI > Run workflow, plates-formes `android` (ou `toutes`), case
« Envoyer l'APK aux testeurs » cochée, notes de version facultatives.

## Mise en place (une seule fois)

1. Console Firebase (https://console.firebase.google.com) : créer un projet
   « MyChess » (Google Analytics inutile).
2. Ajouter une application Android, nom de package **`io.naja.mychess`**
   (pas besoin de télécharger `google-services.json`, l'appli n'utilise pas le SDK Firebase).
   Noter l'**ID d'application** (`1:…:android:…`, Paramètres du projet > Général).
3. Menu App Distribution > « Commencer », puis onglet Testeurs et groupes :
   créer un groupe (ex. alias `amis`) et y ajouter les adresses des testeurs.
4. Google Cloud console > IAM > Comptes de service (même projet) : créer un compte
   `github-mychess` avec le rôle **Administrateur Firebase App Distribution**,
   puis Clés > Ajouter une clé > JSON.
5. GitHub, dépôt > Settings > Secrets and variables > Actions :
   - secret `FIREBASE_SERVICE_ACCOUNT` = contenu complet du fichier JSON ;
   - variable `FIREBASE_ANDROID_APP_ID` = l'ID de l'application Android
     (Paramètres du projet Firebase > Vos applications, forme `1:…:android:…`) ;
   - variable `FIREBASE_TESTER_GROUPS` = `amis` (plusieurs : séparés par des virgules).

## Signature

Sans autre réglage, l'APK est signé avec la clé de debug de l'agent Linux
(`~/.android/debug.keystore` de l'utilisateur du runner) : elle doit rester la même,
sinon les testeurs devront désinstaller avant de mettre à jour. Pour une clé
à soi (indispensable plus tard pour le Play Store) :

    keytool -genkeypair -v -keystore mychess-release.keystore -alias mychess \
      -keyalg RSA -keysize 4096 -validity 10000
    base64 -i mychess-release.keystore | pbcopy   # macOS

puis les secrets `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`,
`ANDROID_KEY_ALIAS` (`mychess`) et, si différent, `ANDROID_KEY_PASSWORD`.
Garder le fichier keystore et son mot de passe en lieu sûr : sans eux, plus de mise à jour possible.

Chaque build reçoit `versionCode` = numéro du build, pour que les téléphones
voient une mise à jour.
