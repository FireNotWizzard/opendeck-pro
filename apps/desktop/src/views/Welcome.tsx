import { FolderPlus, Speaker, Library as Books, Usb } from 'lucide-react';
import { importFiles, openSettings } from '../lib/actions';
import { tr } from '../lib/i18n';
import { closeModal, openModal } from '../lib/overlay';
import { setPrefs } from '../lib/prefs';
import { patchSettings, useSettings } from '../lib/store';
import { Btn, Seg } from '../ui/controls';
import { Modal } from '../ui/overlays';
import { ImportCollection } from './LibraryTools';

/** Premier lancement : trois choses utiles, toutes faisables plus tard. */
function Welcome() {
  const lang = useSettings((s) => s.lang);
  const done = () => {
    setPrefs({ welcomed: true });
    closeModal();
  };
  return (
    <Modal title={tr('Bienvenue dans OpenDeck Pro', 'Welcome to OpenDeck Pro')}>
      <p className="lead">{tr('Tout reste sur cet ordinateur. Rien n’est à créer, rien n’est à payer.', 'Everything stays on this computer. No account, nothing to pay.')}</p>
      <div className="choices">
        <button type="button" onClick={() => {
          done();
          void importFiles(true);
        }}><b><FolderPlus size={17} /> {tr('Ajouter ma musique', 'Add my music')}</b><span>{tr('Choisissez un dossier. L’analyse démarre seule.', 'Pick a folder. Analysis starts by itself.')}</span></button>
        <button type="button" onClick={() => {
          done();
          openModal('collection', <ImportCollection />);
        }}><b><Books size={17} /> {tr('Reprendre une collection', 'Bring a collection')}</b><span>{tr('rekordbox, Traktor, Serato ou M3U, avec cues et playlists.', 'rekordbox, Traktor, Serato or M3U, with cues and playlists.')}</span></button>
        <button type="button" onClick={() => {
          done();
          openSettings('audio');
        }}><b><Speaker size={17} /> {tr('Choisir la carte son', 'Choose the sound card')}</b><span>{tr('Sorties salle et casque, latence.', 'Room and headphone outputs, latency.')}</span></button>
        <button type="button" onClick={() => {
          done();
          openSettings('midi');
        }}><b><Usb size={17} /> {tr('Mon contrôleur', 'My controller')}</b><span>{tr('Tous les modèles : reconnu, ou configuré en le manipulant.', 'Any model: recognised, or set up by moving its controls.')}</span></button>
      </div>
      <div className="modal-foot"><Seg<'fr' | 'en'> label={tr('Langue', 'Language')} value={lang} options={[{ v: 'fr', label: 'Français' }, { v: 'en', label: 'English' }]} onChange={(v) => void patchSettings({ lang: v }).then(() => openWelcome())} /><span className="grow" /><Btn className="primary" onClick={done}>{tr('Commencer', 'Start')}</Btn></div>
    </Modal>
  );
}
export const openWelcome = () => openModal('welcome', <Welcome />);
