import { Download } from 'lucide-react';
import { openSettings } from '../lib/actions';
import { bytes, percent } from '../lib/format';
import { tr } from '../lib/i18n';
import { engineLabel, installModel, useStemsInfo } from '../lib/stems';
import { Btn, cx } from './controls';

/** Moteur de séparation réellement utilisé, ou de quoi l'installer en un clic. */
export function StemEngine({ onlyMissing, className }: { onlyMissing?: boolean; className?: string }) {
  const [info, reload, progress] = useStemsInfo();
  if (!info) return null;
  const e = info.engine;
  if (progress !== null) return <span className={cx('stem-engine', className)} role="status"><i className="spin" /> {tr('Téléchargement et essai', 'Downloading and testing')} {percent(progress)}</span>;
  if (e.state === 'ready') {
    return onlyMissing ? null : (
      <button type="button" className={cx('stem-engine', e.ai && 'ai', className)} title={tr('Réglages des stems', 'Stem settings')} onClick={() => openSettings('stems')}>
        {engineLabel(e.name, e.ai, e.stems, e.backend)}
      </button>
    );
  }
  const size = info.models.find((m) => m.id === e.model)?.size ?? 0;
  return (
    <Btn small className={cx('stem-missing', className)} title={`${e.name}, ${bytes(size)}`} onClick={() => void installModel(e.model, e.name).then(reload)}>
      <Download size={13} /> {e.state === 'noModel' ? tr('Aucun modèle IA — Télécharger', 'No AI model — Download') : tr('Moteur de calcul absent — Télécharger', 'Compute engine missing — Download')}
    </Btn>
  );
}
