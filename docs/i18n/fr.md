# MySkills · Prise en main

[Accueil](../../README.md) · [Langues](../languages.md) · [Télécharger la version 1.0.3](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3) · [Voir la démo en anglais](https://hanklei818.github.io/MySkills/#watch)

L’agent affirme avoir corrigé le calcul des frais de port. A-t-il réussi à charger le skill de test avant de répondre ? MySkills rassemble, pour chaque tour, votre demande, les traces d’utilisation des skills et la réponse finale. Vous pouvez ainsi distinguer ce que l’agent annonce de ce que le journal permet de vérifier.

Au premier lancement, choisissez **Français** en haut de l’écran d’accueil. Vous pouvez aussi ouvrir **Settings → Appearance → Language**. Le changement est immédiat et mémorisé dans cet espace de travail. Les conversations, les noms des skills et le code restent dans leur langue d’origine.

![Session fictive de la boutique Paper Kite dans la version anglaise](../../assets/replay.png)

## Installer l’application

Téléchargez le fichier de votre plateforme et `SHA256SUMS` depuis la même version. Exécutez la commande indiquée et comparez la valeur obtenue à celle du fichier correspondant. En cas de différence, arrêtez l’installation.

| Système | Vérifier | Lancer |
| --- | --- | --- |
| Mac avec puce Apple | `shasum -a 256 MySkills-macOS.zip` | Décompressez l’archive et ouvrez MySkills.app. La signature est locale, sans notarisation Apple. |
| Windows x64 | `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` | Ouvrez l’exécutable. Il ne porte pas de signature d’éditeur. |
| Linux x64 | `sha256sum MySkills-Linux-x64.tar.gz` | Décompressez et lancez `./myskills` avec X11 ou Wayland et OpenGL. |

## Essayer sans partager son historique

Placez [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/demo.py) à côté de l’application décompressée. Exécutez `python3 demo.py --language fr` ou `py demo.py --language fr` sous Windows. Seul cet exemple nécessite Python 3.8 ou une version ultérieure. Il utilise un répertoire temporaire, sans compte ni clé de modèle.

Vous pouvez également partir du code source avec Rust stable et les [outils de compilation](../guide.md#build-from-source).

```sh
cargo build --release --locked
python3 scripts/demo.py --check
python3 scripts/demo.py --language fr
```

1. Dans **Relecture**, ouvrez **Corriger la livraison offerte dès 50 $**. Si le titre manque, utilisez **Charger les titres** ou recherchez `#552b04`. Sélectionnez **Voir les échanges** pour afficher le texte.
2. Dans **Conversation**, le premier tour explique pourquoi une commande de 50 dollars a été facturée 55 dollars. Au deuxième tour, **Échec de la requête** apparaît pour `cart-tests`. La réponse indique qu’aucun test n’a été exécuté.
3. Cliquez sur **Rétabli au tour 3**. Le journal confirme alors le chargement. Au quatrième tour, l’agent annonce les résultats pour 49,99, 50 et 50,01 dollars. Il s’agit d’une conversation fictive. La démo n’exécute aucun test sur une boutique réelle.
4. **Par skill** regroupe les événements par skill. **Chronologie** permet de revenir à un tour précis. Dans la session FreeHand **Check guest checkout**, la mention **Lecture déduite** signale l’absence d’une confirmation fiable. Réservez votre verdict au résultat que vous avez réellement vérifié.

## Utiliser ses propres données

Fermez la démo, puis lancez l’application directement. Sélectionnez **Commencer**. Autorisez d’abord un seul agent et vérifiez séparément les dossiers de skills et les journaux. La période initiale couvre les fichiers modifiés au cours des 30 derniers jours. Vous pouvez laisser l’assistant IA désactivé. Utilisez `⌘2` ou `Ctrl+2` pour revenir à la relecture, et `⌘K` ou `Ctrl+K` pour rechercher une session.

Si une session manque, vérifiez la période, les autorisations et les filtres. Pour afficher une réponse, le journal d’origine doit encore être accessible. Les formats pris en charge sont détaillés dans le [guide de compatibilité](../guide.md#compatibility).

L’index et la relecture fonctionnent hors ligne. Une analyse assistée peut envoyer des données au modèle configuré et consommer votre quota. La synchronisation Git peut transférer les paquets sélectionnés. Examinez les fichiers et la destination avant de confirmer. Pour [signaler un problème](../../SECURITY.md), utilisez des exemples fictifs et ne joignez ni journaux réels, ni clés, ni base de données.
