# Hercules DJ Console Mk2

[Tous les contrôleurs](../CONTROLLERS.md)

OpenDeck Pro reconnaît le Mk2 dès qu'il est branché, sans réglage : en USB direct (HID) ou en MIDI selon le système.
Ses 47 commandes et ses 14 voyants sont décrits dans
[`crates/hardware/profiles/hercules-mk2.json`](../../crates/hardware/profiles/hercules-mk2.json).

> **État honnête.** Le pilote a été testé contre un simulateur qui reproduit les octets HID et les messages MIDI, pas
> contre un vrai boîtier. L'assistant décrit plus bas dit en deux minutes si le vôtre répond comme prévu, et corrige
> ce qui diffère.

## Brancher

Évitez les concentrateurs USB : le Mk2 est alimenté par le port et comporte une carte son.

### Linux
```bash
./deploy/linux/install-udev.sh           # une seule fois ; inutile avec le paquet .deb, qui le fait
./deploy/linux/install-udev.sh --check   # vérifie les règles, le contrôleur et les droits
```
Débranchez puis rebranchez. Le Mk2 est lu en HID, joystick et bouton Source compris. `--uninstall` retire tout.

### Windows 10 et 11
1. Installez le paquet **HDJCSeries PC 2023.HDJS.2**, prévu pour Windows 10 et 11, depuis la
   [page de support du DJ Console Mk2](https://support.hercules.com/en/product/djconsolemk2-en). La 2020.HDJS.1 s'arrête à
   Windows 8.1.
2. Redémarrez, puis branchez le Mk2. Il apparaît comme port MIDI et OpenDeck Pro le choisit seul.

| Mode | Ce qu'il donne | Quand le choisir |
|---|---|---|
| Pilote Hercules, port MIDI | Tout sauf Source et le joystick, absents du MIDI | Cas normal sous Windows |
| Carte son du Mk2 en WASAPI | Master et casque sur le boîtier | Si l'ASIO n'est pas proposé ou ne s'ouvre pas |
| Carte son du Mk2 en ASIO | La réaction la plus vive | À essayer d'abord si le pilote Hercules l'installe : elle apparaît alors dans Réglages, Contrôleurs et Audio |

**Le son marche mais plus aucune commande ne répond (Windows 11, 2026).** Le nouveau service MIDI de Windows, arrivé
avec la mise à jour KB5074105, est en cause d'après
[le forum d'Hercules](https://community.hercules.com/community/other-dj-controllers/midi-control-surface-failure-hercules-dj-console-mk2-windows-11-compatibility-issue-kb5074105).
Aucun correctif officiel n'était publié à notre connaissance en décembre 2026. Des utilisateurs s'en sortent en
désinstallant cette mise à jour, ce que nous n'avons pas pu vérifier.

**Le Mk2 n'est pas reconnu du tout.** Il lui faut le micrologiciel dont la version finit par **16** : Hercules le dit
obligatoire avec les contrôleurs USB 3. La mise à jour, proposée sur la page de support, se fait depuis un PC sans port
USB 3, ou sous Windows 7 ou 8.0.

### macOS
Installez le paquet **HDJCSeries MAC** de la même page de support (OS X 10.11 à macOS 27, Apple Silicon compris). Le Mk2
devient un port MIDI.

## Tester et calibrer

Réglages, **Contrôleurs**, bouton **Tester et calibrer**. L'assistant demande chaque geste, compare le signal reçu au
profil, et vous laisse passer ce qui ne répond pas. Il mesure ensuite le nombre de crans par tour des jogs et des
encodeurs de pitch. Pendant le test, la console n'agit pas sur les decks : rien ne bouge dans un set en cours. À la
fin, **Copier le rapport** donne un résumé sans donnée personnelle : c'est ce qu'il faut joindre à une demande d'aide.

Sans boîtier, activez le **Contrôleur virtuel** dans la vue Diagnostic, en HID ou en MIDI. Chaque geste passe par le même pilote.
En ligne de commande :
```bash
opendeck-cli controller --help
```

## Ce que fait chaque commande

**Shift** = maintenir **Source** du côté concerné. Le MIDI ne transmet pas ce bouton : les fonctions Shift existent
donc en HID seulement. Ailleurs, elles restent accessibles à la souris et au clavier.

| Commande | Action | Avec Shift |
|---|---|---|
| Lecture | Lecture, pause | Censure tant qu'on tient |
| CUE | Point CUE, écoute tant qu'on tient | Retour au début |
| Auto-Beat | Synchro | Deck maître |
| Précédent, Suivant | Saut de 4 temps | Saut de 32 temps |
| Pitch bend − et + | Ralentit, accélère tant qu'on tient | |
| Load | Charge le morceau sélectionné | Éjecte |
| Casque | Pré-écoute | |
| MASTER TEMPO, appui bref | Verrouille la tonalité | Tempo d'origine |
| MASTER TEMPO, appui long | Jog en mode vinyle, le voyant pulse | |
| Mode | Rôle suivant des boutons 1 à 3 | Passe au deck 3 ou 4 |
| Pitch | Tempo | Réglage dix fois plus fin |
| Jog | Rattrape le calage, ou scratche en mode vinyle | Avance huit fois plus vite |
| Volume | Volume | Gain d'entrée |
| Aigu, médium, grave | Égaliseur | Aigu : filtre |
| Crossfader | Crossfader | |
| Split | Pré-écoute à gauche, master à droite | |
| Mix | Mélange casque à moitié | |
| Joystick, haut et bas | Fait défiler la liste, plus vite en inclinant | |
| Joystick, gauche et droite | Change de panneau | |

### Boutons 1, 2 et 3

| Mode (voyant) | 1 | 2 | 3 | Avec Shift |
|---|---|---|---|---|
| **FX** | Effet 1 | Effet 2 | Effet 3 | Coupe voix, batterie, basse |
| **CUE** | Hot cue 1 | Hot cue 2 | Hot cue 3 | Efface le repère |
| **LOOP** | Boucle de 4 temps | Moitié | Double | Roll de 1/2, 1/4, 1/8 temps |
| **Kill** (les trois) | Aigu | Médium | Grave | Slicer 2, 4, 6 |

### Voyants
Lecture reste allumé pendant la lecture et clignote quand un morceau est prêt ou sur le point de finir. CUE s'allume
quand la tête est sur le point CUE, Auto-Beat quand la synchro est active.

## Pourquoi un mode vinyle ?
Les jogs du Mk2 ne sentent pas le doigt : ils n'envoient que des crans. Le logiciel ne peut pas deviner si vous
rattrapez un calage ou si vous scratchez, d'où l'appui long sur MASTER TEMPO.

Réglages, **Contrôleurs**, en bas de page : crans par tour, sensibilité, inertie, délai de fin de scratch, crans de pitch, sens du
crossfader, longueur des sauts et des boucles, reprise douce. Avec la reprise douce, un potentiomètre n'agit qu'après
avoir rejoint la valeur affichée : aucun saut de volume en changeant de deck.

## Parasites et coupures
- **Souffle ou bourdonnement** : boucle de masse. Branchez l'ordinateur et la sono sur la même prise, ou utilisez un
  boîtier d'isolation (DI) entre le Mk2 et la sono.
- **Claquements réguliers** : montez le tampon d'un cran dans Réglages, Audio, et regardez « Coupures (XRUN) » dans la vue
  Diagnostic.
- **Claquements pendant les gestes** : essayez un autre port USB, sans concentrateur, et coupez la mise en veille USB
  du système.
- La carte son du Mk2 a quatre voies : 1-2 pour la salle, 3-4 pour le casque. Une autre carte peut prendre la salle,
  avec le Mk2 en simple contrôleur : c'est le réglage **Casque sur une autre carte**.
