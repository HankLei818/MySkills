# MySkills · Prise en main

[Accueil](../../README.md) · [Télécharger MySkills 1.0.5](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5) · [Démo sous-titrée en français](https://hanklei818.github.io/MySkills/?cc=fr#watch)

Votre agent dit que les tests passent. A-t-il chargé le skill de test du premier coup ? MySkills affiche, tour par tour, votre question, les traces d’utilisation des skills et la réponse finale. La relecture fonctionne hors ligne, sans compte ni clé d’API.

## Installer l’application

Téléchargez le fichier adapté à votre système et [SHA256SUMS](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/SHA256SUMS). Dans le dossier de téléchargement, exécutez la commande indiquée. Si le résultat diffère de la valeur indiquée pour ce fichier dans la liste, ne l’ouvrez pas.

| Système | Vérification | Après vérification |
| --- | --- | --- |
| Mac avec puce Apple | `shasum -a 256 MySkills-macOS.dmg` | Ouvrez l’image disque, faites glisser `MySkills.app` dans Applications, puis éjectez l’image. La signature est locale et l’application n’est pas notariée par Apple. |
| Windows x64 | `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` dans PowerShell | Lancez l’exécutable non signé. Si `VCRUNTIME140.dll` manque, consultez les [notes de version](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5). |
| Linux x64 | `sha256sum MySkills-Linux-x64.tar.gz` | Il faut glibc 2.39 ou plus, OpenGL et X11 ou Wayland. Extrayez l’archive et lancez `./myskills`. |

En cas de doute sur la provenance du fichier, gardez les protections du système activées et [compilez l’application](../guide.md#build-from-source).

## Utiliser ses propres données

1. Ouvrez MySkills. Si l’accueil est en anglais, sélectionnez **Français** en haut à droite. Cliquez sur **Commencer**.
2. À côté de **Journaux de session**, cliquez sur **Choisir les sources**. Cochez les agents voulus, puis cliquez sur **Terminé**. Par défaut, seuls les journaux modifiés ces 30 derniers jours sont inclus. Les dossiers de skills se règlent séparément.
3. Cliquez sur **Suivant**. Pour travailler hors ligne, choisissez **Laisser désactivé** dans **Assistant IA**, puis **Lancer l’analyse**.
4. Ouvrez **Relecture** avec `⌘2` ou `Ctrl+2`. Recherchez le projet et cliquez sur le titre de la session. Si le texte reste masqué, cliquez sur **Voir les échanges**.

Il manque une session ? Sélectionnez **Toutes les sessions**. Vérifiez la période et l’accès au journal d’origine dans **Paramètres → Sources et accès**. Pour retrouver une question intermédiaire, choisissez **Tous les tours** dans **Conversation**. [Formats compatibles](../guide.md#compatibility)

## Essayer sans partager son historique

Téléchargez [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/demo.py). Sous Windows et Linux, placez-le dans le dossier de l’exécutable. Ouvrez un terminal dans le dossier du script. Seule la démo nécessite Python 3.8 ou plus.

- macOS — `python3 demo.py --binary /Applications/MySkills.app --language fr`
- Windows — `py -3 demo.py --language fr`
- Linux — `python3 demo.py --language fr`

Ouvrez **Corriger la livraison offerte dès 50 $** ou recherchez `#552b04`. Pourquoi payer 5 $ de port pour un panier de 50 $ ? La première réponse relève que la condition `> 50` exclut 50 $ tout juste.

![Session fictive de la boutique Paper Kite dans l’interface anglaise](../../assets/replay.png)

Au tour 2, **Échec de la requête** apparaît à côté de `cart-tests`. Aucun test n’a été lancé, selon l’agent. Cliquez sur **Compétence chargée au tour 3** pour vérifier que le skill a bien été chargé. Au tour 4, l’agent annonce trois tests réussis. Seuls les résultats des tests permettraient de le confirmer.

Comparez les deux skills dans **Par skill**. Dans la session FreeHand **Check guest checkout**, **Lecture déduite** indique que le journal contient une demande de lecture sans confirmation de réussite.

La [démo](../demo.md) ne teste aucune boutique réelle. Elle efface ses journaux fictifs à la fermeture normale de l’application.

## Protéger ses données

L’index local contient des chemins et des métadonnées. Vérifiez les titres et les chemins avant de partager une capture. L’analyse par IA peut transmettre des données au service configuré et consommer votre quota. Vérifiez le dépôt et les fichiers avant d’activer la synchronisation Git ou les sauvegardes programmées.

[Signalez un bug](https://github.com/HankLei818/MySkills/issues/new/choose) avec un exemple fictif. [Signalez une faille en privé](https://github.com/HankLei818/MySkills/security/advisories/new). Ne joignez ni journaux réels, ni base de données, ni identifiants.
