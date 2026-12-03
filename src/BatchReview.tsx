import { Dialog } from "./Dialog";
import type { Media, MediaFormat, OutputOptions } from "./types";
import { formatLabel, plural, size } from "./utils";

export const largeBatch = 20;

export type BatchMedia = {
  duration: number | null;
  alreadyAvailable?: boolean;
  source?: Media;
};

// yt-dlp returns formats in ascending preference. The audio path asks for
// bestaudio/best, so use the last audio-only format before a combined format.
function audioSource(media: Media): MediaFormat | undefined {
  const ranked = [...media.formats].reverse();
  return ranked.find((stream) => stream.audio && !stream.video) ??
    ranked.find((stream) => stream.audio);
}

export function SourceQuality({ media, output }: { media: Media; output: OutputOptions }) {
  const stream = audioSource(media);
  const name = stream?.audioCodec;
  const rate = stream?.audioBitrate;
  return (
    <small className="source-quality">
      <span>Source audio · {name ?? "Codec inconnu"} · {rate ? `${Math.round(rate)} kbit/s` : "Débit non communiqué"}</span>
      <span>Sortie · {formatLabel(output)}</span>
    </small>
  );
}

function estimate(media: BatchMedia[], output: OutputOptions) {
  let minimum = 0;
  let maximum = 0;
  let unknown = 0;
  let transfer = 0;
  let unknownTransfer = 0;
  const rates: Record<string, number> = { mp3: output.bitrate, m4a: 192, opus: 160, wav: 1411.2, flac: 1411.2 };
  for (const track of media) {
    const source = track.source && output.kind === "audio" ? audioSource(track.source) : undefined;
    if (source?.fileSize) transfer += source.fileSize;
    else unknownTransfer++;
    const seconds = track.duration ?? 0;
    const rate = output.kind === "audio" ? rates[output.format] : undefined;
    if (rate && Number.isFinite(seconds) && seconds > 0) {
      const bytes = Math.ceil(seconds * rate * 125);
      minimum += output.format === "flac" ? Math.round(bytes * 0.45) : bytes;
      maximum += bytes;
    } else if (output.kind === "audio" && output.format === "original" && source?.fileSize) {
      minimum += source.fileSize;
      maximum += source.fileSize;
    } else {
      unknown++;
    }
  }
  return { minimum, maximum, unknown, transfer, unknownTransfer };
}

function diskSize(bytes: number) {
  if (bytes < 1024 ** 3) return size(bytes);
  return `${(bytes / 1024 ** 3).toLocaleString("fr-FR", { maximumFractionDigits: 2 })} Go`;
}

export type BatchEstimate = {
  items: BatchMedia[];
  output: OutputOptions;
  available: number;
  finish: (proceed: boolean) => void;
};

export function BatchReview({ items, output, available, finish }: BatchEstimate) {
  const fresh = items.filter((item) => !item.alreadyAvailable);
  const { minimum, maximum, unknown, transfer, unknownTransfer } = estimate(fresh, output);
  const insufficient = available === 0 || minimum > available;
  const estimateText = !maximum
    ? "Indisponible"
    : minimum === maximum ? `Environ ${diskSize(maximum)}` : `${diskSize(minimum)} à ${diskSize(maximum)}`;
  return (
    <Dialog titleId="batch-review-title" cancel={() => finish(false)}>
      <h2 id="batch-review-title">Espace disque avant le téléchargement</h2>
      <p className="dialog-path">{output.destination}</p>
      <dl className="review-values">
        <div><dt>Fichiers à ajouter</dt><dd>{fresh.length.toLocaleString("fr-FR")}</dd></div>
        <div><dt>Fichiers existants ignorés</dt><dd>{(items.length - fresh.length).toLocaleString("fr-FR")}</dd></div>
        <div><dt>Espace disponible</dt><dd>{diskSize(available)}</dd></div>
        <div><dt>Fichiers de sortie · {formatLabel(output)}</dt><dd>{estimateText}</dd></div>
        <div>
          <dt>Données à télécharger</dt>
          <dd>{transfer ? `Environ ${diskSize(transfer)}${unknownTransfer ? " (partiel)" : ""}` : "Taille des sources inconnue"}</dd>
        </div>
      </dl>
      {unknown > 0 && <p className="hint">{plural(unknown, "fichier sans estimation", "fichiers sans estimation")}.</p>}
      {["flac", "wav"].includes(output.format) && <p className="hint">Estimation en stéréo à 44,1 kHz et 16 bits.</p>}
      <p className="hint">La conversion peut aussi utiliser des fichiers temporaires. D’autres titres peuvent être ignorés si leur source est indisponible.</p>
      {insufficient && <p className="field-error" role="alert">L’espace libre est insuffisant. Libérez de la place ou choisissez un autre dossier ou format.</p>}
      {!insufficient && maximum > available && <p className="hint" role="status">L’estimation haute dépasse l’espace libre. Le lot peut manquer de place.</p>}
      <div className="dialog-actions">
        <button type="button" className="secondary" onClick={() => finish(false)}>Annuler</button>
        <button type="button" className="primary" disabled={insufficient} onClick={() => finish(true)}>Lancer le téléchargement</button>
      </div>
    </Dialog>
  );
}
