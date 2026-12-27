# MySkills · Prise en main

[Accueil](../../README.md) · [Télécharger MySkills 1.4.0](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0) · [Démo sous-titrée en français](https://hanklei818.github.io/MySkills/?cc=fr#watch)

Votre agent dit que les tests passent. A-t-il chargé le skill de test du premier coup ? MySkills affiche, tour par tour, votre question, les traces d’utilisation des skills et la réponse finale. La relecture fonctionne hors ligne, sans compte ni clé d’API.

## Installer l’application

Téléchargez le fichier adapté à votre système et [SHA256SUMS](https://github.com/HankLei818/MySkills/releases/download/v1.4.0/SHA256SUMS). Dans le dossier de téléchargement, exécutez la commande indiquée. Si le résultat diffère de la valeur indiquée pour ce fichier dans la liste, ne l’ouvrez pas.

| Système | Vérification | Après vérification |
| --- | --- | --- |
| Mac avec puce Apple | `shasum -a 256 MySkills-macOS.dmg` | Ouvrez l’image disque, faites glisser `MySkills.app` dans Applications, puis éjectez l’image. La signature est locale et l’application n’est pas notariée par Apple. |
| Windows x64 | `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` dans PowerShell | Lancez l’exécutable non signé. Si `VCRUNTIME140.dll` manque, consultez les [notes de version](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0). |
| Linux x64 | `sha256sum MySkills-Linux-x64.tar.gz` | Il faut glibc 2.39 ou plus, OpenGL et X11 ou Wayland. Extrayez l’archive et lancez `./myskills`. |

En cas de doute sur la provenance du fichier, gardez les protections du système activées et [compilez l’application](../guide.md#build-from-source).

## Utiliser ses propres données

1. Cliquez sur **Revoir mes sessions** et choisissez un client.
2. Précisez la période (30 jours par défaut). Vous pouvez aussi cocher ses dossiers de skills.
3. Cliquez sur **Confirmer et analyser**. Le tableau de bord présente les échecs à vérifier et les tâches récentes.
4. Ouvrez **Relecture** avec `⌘2` ou `Ctrl+2`. Recherchez le projet et cliquez sur le titre de la session. Si le texte reste masqué, cliquez sur **Voir les échanges**.

Il manque une session ? Sélectionnez **Toutes les sessions**. Vérifiez la période et l’accès au journal d’origine dans **Paramètres → Sources et accès**. Pour retrouver une question intermédiaire, choisissez **Tous les tours** dans **Conversation**. [Formats compatibles](../guide.md#compatibility)

## Essayer sans partager son historique

Dans l’accueil ou l’aide, cliquez sur **Essayer la démo**. Le tour 2 d’une boutique fictive s’ouvre sans accès à vos dossiers. Quittez la démo pour effacer les trois sessions. Le [script Python](../demo.md) reste disponible pour une vérification en ligne de commande.

Pourquoi payer 5 $ de port pour un panier de 50 $ ? La première réponse relève que la condition `> 50` exclut 50 $ tout juste.

![Session fictive de la boutique Paper Kite dans l’interface anglaise](../../assets/replay.png)

Au tour 2, **Échec de la requête** apparaît à côté de `cart-tests`. Aucun test n’a été lancé, selon l’agent. Cliquez sur **Compétence chargée au tour 3** pour vérifier que le skill a bien été chargé. Au tour 4, l’agent annonce trois tests réussis. Seuls les résultats des tests permettraient de le confirmer.

Comparez les deux skills dans **Par skill**. Dans la session FreeHand **Achat sans compte**, **Lecture déduite** indique que le journal contient une demande de lecture sans confirmation de réussite.

La [démo](../demo.md) ne teste aucune boutique réelle. Elle efface ses journaux fictifs à la fermeture normale de l’application.

## Retrouver un problème

Cliquez sur un chiffre du tableau de bord pour voir les échecs à examiner, les liens rompus, les copies identiques ou les versions qui portent le même nom. Filtrez par projet ou par client pour retrouver le tour concerné. Après avoir réparé un lien, ajoutez-le aux vérifications et contrôlez son emplacement d’origine.

## Tester une modification

Dans **Vérifier la modification**, utilisez deux cas. Le premier doit rétablir le total d’un tableau. Le second doit conserver les en-têtes quand le tableau est vide. Vérifiez le nombre de requêtes avant l’envoi. Dans **Suivi des améliorations**, comparez les deux résultats, puis vérifiez l’agent choisi et l’emplacement de l’ancienne version. Seules les nouvelles tâches où l’agent a chargé la version testée entrent dans le bilan.

Dans **Expériences → Vérification hors ligne**, ouvrez [l’exemple de livraison](../../examples/review/README.md). Le brouillon oublie de facturer les frais sur la commande de 49,99 $. Sélectionnez **#2** pour comparer les deux résultats avant de copier le résumé Markdown. Aucun compte n’est nécessaire.

## Changer d’ordinateur

Dans **Sauvegarde et synchro → Changer d’appareil**, sélectionnez les compétences à copier avec Git. Gardez les évaluations et les expériences dans un instantané privé de l’espace de travail. Sur le nouvel ordinateur, vérifiez les scripts manquants et le dossier de destination. La récupération crée un brouillon. Pour l’installer, confirmez le chemin proposé.

Si vous avez modifié des fichiers sur les deux ordinateurs, comparez-les à la version commune et enregistrez vos choix dans un nouveau brouillon. Après un redémarrage, ouvrez **Progression de la migration** pour retrouver les étapes restantes. [Guide en anglais](../guide.md#move-to-another-device)

## Protéger ses données

L’index local contient des chemins et des métadonnées. Vérifiez les titres et les chemins avant de partager une capture. L’analyse par IA peut transmettre des données au service configuré et consommer votre quota. Vérifiez le dépôt et les fichiers avant d’activer la synchronisation Git ou les sauvegardes programmées.

[Signalez un bug](https://github.com/HankLei818/MySkills/issues/new/choose) avec un exemple fictif. [Signalez une faille en privé](https://github.com/HankLei818/MySkills/security/advisories/new). Ne joignez ni journaux réels, ni base de données, ni identifiants.
