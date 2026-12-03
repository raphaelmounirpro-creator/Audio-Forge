import { useEffect, useState, type FormEvent } from "react";
import { ImageIcon } from "lucide-react";
import { Dialog } from "./Dialog";
import { errorMessage, native } from "./services/native";
import type { LibraryTagPreview, LocalCover } from "./types";

export function LibraryTagEditor({ id, fileTitle, close, saved }: {
  id: string;
  fileTitle: string;
  close: () => void;
  saved: () => void;
}) {
  const [original, setOriginal] = useState<LibraryTagPreview | null>(null);
  const [title, setTitle] = useState("");
  const [artist, setArtist] = useState("");
  const [replacement, setReplacement] = useState<LocalCover | null>(null);
  const [imageReady, setImageReady] = useState(false);
  const [imageError, setImageError] = useState(false);
  const [action, setAction] = useState<"image" | "save" | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    let active = true;
    native.previewLibraryTags(id).then((tags) => {
      if (!active) return;
      setOriginal(tags);
      setTitle(tags.title ?? "");
      setArtist(tags.artist ?? "");
    }).catch((reason: unknown) => {
      if (active) setError(errorMessage(reason));
    });
    return () => { active = false; };
  }, [id]);

  const titleChanged = title.trim() !== (original?.title ?? "");
  const artistChanged = artist.trim() !== (original?.artist ?? "");
  const canSave = Boolean(original && !action && (titleChanged || artistChanged || replacement) &&
    (!titleChanged || title.trim()) && (!replacement || imageReady));
  const image = replacement?.preview ?? original?.cover;

  async function choose() {
    setAction("image");
    setError("");
    try {
      const cover = await native.chooseCover();
      if (cover) {
        setImageReady(false);
        setImageError(false);
        if (cover.preview === image && !imageError) setImageReady(true);
        setReplacement(cover);
      }
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setAction(null);
    }
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!original || !canSave) return;
    setAction("save");
    setError("");
    try {
      await native.saveLibraryTags(id, {
        revision: original.revision,
        title: titleChanged ? title.trim() : null,
        artist: artistChanged ? artist.trim() : null,
        cover: replacement ? { path: replacement.path, fingerprint: replacement.fingerprint } : null,
      });
      saved();
    } catch (reason) {
      setError(errorMessage(reason));
      setAction(null);
    }
  }

  return (
    <Dialog titleId="library-tag-title" cancel={() => { if (!action) close(); }}>
      <h2 id="library-tag-title">Modifier les métadonnées</h2>
      <p className="dialog-path">{fileTitle}</p>
      <form onSubmit={save} aria-busy={action === "save"}>
        {original && (
          <>
            <fieldset className="library-tag-fields" disabled={Boolean(action)}>
              <label className="field">
                Titre
                <input value={title} onChange={(event) => setTitle(event.target.value)} maxLength={500} placeholder="Titre non renseigné" />
              </label>
              <label className="field">
                Artiste
                <input value={artist} onChange={(event) => setArtist(event.target.value)} maxLength={500} placeholder="Artiste non renseigné" />
              </label>
              <div className="tag-actions">
                <button type="button" className="secondary" onClick={() => void choose()}>
                  <ImageIcon size={16} aria-hidden="true" />
                  Choisir une pochette
                </button>
                {replacement && (
                  <button type="button" className="text-button" onClick={() => {
                    setReplacement(null);
                    setImageError(false);
                    setError("");
                  }}>Rétablir la pochette d’origine</button>
                )}
              </div>
            </fieldset>
            <div className="library-tag-preview">
              <div className="tag-cover">
                {image && !imageError ? (
                  <img
                    src={image}
                    alt={replacement ? "Nouvelle pochette" : "Pochette actuelle"}
                    onLoad={() => setImageReady(true)}
                    onError={() => { setImageReady(false); setImageError(true); }}
                  />
                ) : <div className="tag-cover-empty"><ImageIcon size={26} aria-hidden="true" /></div>}
              </div>
              <div>
                <h3>Aperçu</h3>
                <p><strong>{title.trim() || fileTitle}</strong></p>
                <p>{artist.trim() || "Artiste non renseigné"}</p>
                <p className="hint">{imageError && replacement ? "Image illisible" :
                  replacement ? "Nouvelle pochette" : original.hasCover && (!image || imageError) ?
                    "Pochette actuelle sans aperçu" : original.hasCover ? "Pochette actuelle" : "Aucune pochette"}</p>
              </div>
            </div>
          </>
        )}
        {!original && !error && <p role="status">Lecture des métadonnées…</p>}
        {error && <p className="field-error" role="alert">{error}</p>}
        <div className="dialog-actions">
          <button type="button" className="secondary" disabled={Boolean(action)} onClick={close}>Annuler</button>
          {original && <button type="submit" className="primary" disabled={!canSave}>
            {action === "save" ? "Enregistrement…" : "Enregistrer dans le fichier"}
          </button>}
        </div>
      </form>
    </Dialog>
  );
}
