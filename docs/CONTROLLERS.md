# Contrôleurs

OpenDeck Pro accepte tous les contrôleurs DJ : ceux qui parlent MIDI, et ceux qui n'envoient que des données USB
brutes. Les modèles courants marchent dès le branchement. Pour les autres, un assistant vous fait bouger chaque commande
une fois. Tout se passe dans **Réglages, Contrôleurs**.

[Reconnus](#reconnus-dès-le-branchement) · [Les autres](#configurer-nimporte-quel-autre-contrôleur) ·
[Carte son](#carte-son-du-contrôleur) · [Rien n'apparaît](#mon-contrôleur-napparaît-pas) ·
[Essayer sans matériel](#essayer-sans-matériel)

## Reconnus dès le branchement

| Fabricant | Modèles |
|---|---|
| Pioneer DJ | DDJ-FLX4, DDJ-400, DDJ-200, DDJ-SB3 |
| Hercules | DJControl Inpulse 200, [Inpulse 200 MK2](HARDWARE_INPULSE_200_MK2.md), 300 et 500, [DJ Console Mk2](controllers/hercules-dj-console-mk2.md) |

> **État honnête.** Ces réglages ont été écrits d'après les listes de messages publiées par les fabricants, et vérifiés
> contre un simulateur. Aucun n'a encore été essayé sur le vrai appareil. Si une commande ne répond pas ou agit à
> l'envers, le bouton **Personnaliser** la corrige en quelques secondes.

## Configurer n'importe quel autre contrôleur

1. Branchez-le. Il apparaît dans la page avec la mention « Pas encore configuré ».
2. Cliquez **Configurer**. L'assistant demande une commande à la fois : lecture, CUE, jog, faders, égaliseurs, pads…
   Bougez-la, il l'associe et passe à la suite.
3. **Je n'ai pas cette commande** saute une étape. Vous pouvez arrêter et reprendre plus tard : tout est gardé.

L'assistant s'épargne du travail : la deuxième voie est déduite de la première quand le contrôleur s'y prête, une rangée
de pads se fait d'un coup, le jog est mesuré sur un tour complet, et le sens du tempo est vérifié.

### Sans MIDI
Certains modèles n'annoncent aucun port MIDI. **Mon contrôleur n'apparaît pas**, puis **Chercher parmi les appareils
USB** : choisissez le vôtre, et l'assistant fonctionne de la même façon. Claviers, souris et clés de sécurité ne sont
jamais lus. Dans ce mode, les voyants du contrôleur restent éteints : chaque fabricant a son propre format, qu'on ne peut
pas deviner.

### Reprendre un réglage Mixxx
**Importer un réglage** lit les fichiers `.midi.xml` de Mixxx : commandes, voyants et sens des potentiomètres. Les
fonctions que Mixxx confie à un script (souvent les jogs et les pads) ne sont pas reprises. L'application dit
combien il en manque, et l'assistant les complète. Ces fichiers ne sont pas fournis ici : ils sont sous GPL, OpenDeck Pro
est sous MIT.

### Tester et corriger
**Tester et corriger**, sur la ligne du contrôleur, ouvre un banc de test : chaque commande se coche quand vous l'actionnez,
chaque voyant s'allume à la demande, et un numéro faux se remplace en un clic. La musique n'est pas touchée pendant le test.

### Reprise des faders
Quand la position d'un fader ne correspond pas à la valeur affichée, **Immédiat** (par défaut) suit le fader, **Croisement**
attend qu'il passe par la valeur, **Relatif** ajoute son mouvement. Chaque commande peut avoir son propre choix.

### Corriger une seule commande
**Voir et corriger chaque commande** ouvre la liste complète : cliquez une fonction, bougez la commande, c'est associé.
On y règle aussi la courbe, le sens, les voyants, une touche Shift, et des
[scripts](#pour-aller-plus-loin).

## Carte son du contrôleur
Si votre contrôleur en contient une, la page la propose : **Utiliser cette carte son** met la salle sur les sorties 1-2
et le casque sur 3-4.

Sous Windows, choisissez-la en **ASIO** quand le fabricant fournit un pilote : c'est la réaction la plus vive. Il suffit
d'installer ce pilote, l'application le trouve seule. Le bouton **Réglages du pilote**, dans Réglages, Audio, ouvre sa
fenêtre. Un seul pilote ASIO peut tourner à la fois, et beaucoup refusent de partager la carte avec un autre logiciel.

## Mon contrôleur n'apparaît pas
- Branchez-le directement sur l'ordinateur, sans multiprise USB, et allumez-le s'il a une alimentation.
- Fermez les autres logiciels DJ : ils peuvent le garder pour eux.
- **Windows, macOS** : installez le pilote du fabricant s'il en propose un, puis redémarrez.
- **Linux**, pour un appareil sans MIDI :
  ```bash
  ./deploy/linux/install-udev.sh                  # une seule fois ; inutile avec le paquet .deb, qui le fait
  ./deploy/linux/install-udev.sh --add 1234:5678  # un fabricant absent de la liste, numéro donné par lsusb
  ./deploy/linux/install-udev.sh --check          # vérifie les règles, l'appareil et les droits
  ```
  Débranchez puis rebranchez. `--uninstall` retire tout.
- **Il apparaît mais rien ne bouge** : `opendeck-cli controller monitor --seconds 30` montre ce qu'il envoie.

## Essayer sans matériel
Vue **Diagnostic**, **Contrôleur virtuel** : une console à l'écran passe par le même chemin qu'une vraie. Elle sert aussi
à découvrir l'assistant.

## Pour aller plus loin
Un réglage est un petit texte JSON : **Copier pour le partager** le met dans le presse-papiers, et **Importer un réglage** le
relit depuis un fichier. Il peut contenir un script [Rhai](https://rhai.rs/book), isolé et limité en temps, pour ce qu'une simple association ne
sait pas faire.

Pour ajouter un modèle à ceux reconnus d'office : `crates/hardware/src/builtin.rs`, avec un test.

### Sources
- Pioneer DJ : [messages MIDI du DDJ-SB3](https://www.pioneerdj.com/-/media/pioneerdj/software-info/controller/ddj-sb3/ddj-sb3_midi_message_list_e2.pdf),
  et la liste équivalente du DDJ-FLX4 publiée sur le même site.
- Hercules : tableaux de commandes MIDI des
  [pages de support DJControl Inpulse](https://support.hercules.com/en/product/djcontrolinpulse200-en/).
