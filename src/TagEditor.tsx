import { ImageOff, ImagePlus, LoaderCircle, UserRound, X } from "lucide-react";
import { errorMessage, native } from "./services/native";
import type { Media, TrackTags } from "./types";
import { splitArtistTitle } from "./utils";

/** Title, artist and cover shown and corrected before an MP3 is queued. */
export interface TagDraft {
  title: string;
  artist: string;
  channel: string | null;
  /** Fields read from a clear "Artiste - Titre" video title. */
  suggestion: { artist: string; title: string } | null;
  thumbnail: string | null;
  useThumbnail: boolean;
  thumbnailPreview: string | null;
  thumbnailError: string | null;
  loadingThumbnail: boolean;
  local: { path: string; preview: string } | null;
}

export function initialDraft(media: Media): TagDraft {
  const music = media.music ?? {};
  const artist = music.artist ?? "";
  return {
    title: music.track ?? media.title,
    artist,
    channel: music.channel ?? null,
    suggestion: artist ? null : splitArtistTitle(media.title),
    thumbnail: music.thumbnail ?? null,
    useThumbnail: false,
    thumbnailPreview: null,
    thumbnailError: null,
    loadingThumbnail: false,
    local: null,
  };
}

/** Tags sent to the engine; a local image takes precedence. */
export function draftTags(draft: TagDraft): TrackTags {
  return {
    title: draft.title.trim(),
    artist: draft.artist.trim() || null,
    cover: draft.local
      ? { kind: "local", path: draft.local.path }
      : draft.useThumbnail && draft.thumbnail
        ? { kind: "thumbnail", url: draft.thumbnail }
        : null,
  };
}

type Update = (change: (draft: TagDraft) => TagDraft) => void;

export function TagEditor({
  id,
  draft,
  update,
  report,
  disabled,
}: {
  id: string;
  draft: TagDraft;
  update: Update;
  report: (error: unknown) => void;
  disabled: boolean;
}) {
  const patch = (value: Partial<TagDraft>) =>
    update((old) => ({ ...old, ...value }));
  async function toggleThumbnail(on: boolean) {
    patch({ useThumbnail: on });
    if (!on || !draft.thumbnail || draft.thumbnailPreview) return;
    patch({ loadingThumbnail: true, thumbnailError: null });
    try {
      const preview = await native.thumbnail(draft.thumbnail);
      patch({ thumbnailPreview: preview, loadingThumbnail: false });
    } catch (error) {
      patch({ thumbnailError: errorMessage(error), loadingThumbnail: false });
    }
  }
  async function chooseImage() {
    try {
      const image = await native.chooseCover();
      if (image) patch({ local: image });
    } catch (error) {
      report(error);
    }
  }
  const preview =
    draft.local?.preview ??
    (draft.useThumbnail ? draft.thumbnailPreview : null);
  return (
    <fieldset className="tag-editor" disabled={disabled}>
      <legend>Informations écrites dans le MP3</legend>
      <div className="tag-cover">
        {preview ? (
          <img src={preview} alt="Pochette retenue" />
        ) : (
          <div className="tag-cover-empty" aria-label="Aucune pochette">
            {draft.loadingThumbnail ? (
              <LoaderCircle size={22} className="spin" />
            ) : (
              <ImageOff size={22} />
            )}
          </div>
        )}
      </div>
      <div className="tag-fields">
        <label htmlFor={`${id}-title`}>Titre</label>
        <input
          id={`${id}-title`}
          value={draft.title}
          maxLength={500}
          aria-invalid={!draft.title.trim()}
          onChange={(e) => patch({ title: e.target.value })}
        />
        <label htmlFor={`${id}-artist`}>Artiste</label>
        <input
          id={`${id}-artist`}
          value={draft.artist}
          maxLength={500}
          placeholder="Laissé vide sans crédit fiable"
          onChange={(e) => patch({ artist: e.target.value })}
        />
        {draft.suggestion && !draft.artist.trim() && (
          <p className="tag-hint">
            Le titre de la vidéo semble suivre « Artiste - Titre » : artiste «{" "}
            {draft.suggestion.artist} », titre « {draft.suggestion.title} ».{" "}
            <button
              type="button"
              className="text-button"
              onClick={() =>
                patch({
                  artist: draft.suggestion?.artist ?? "",
                  title: draft.suggestion?.title ?? draft.title,
                })
              }
            >
              Utiliser ces deux champs
            </button>
          </p>
        )}
        {draft.channel && (
          <>
            <label htmlFor={`${id}-channel`}>Chaîne YouTube</label>
            <div className="tag-channel">
              <input id={`${id}-channel`} value={draft.channel} readOnly />
              <button
                type="button"
                className="secondary"
                onClick={() => patch({ artist: draft.channel ?? "" })}
              >
                <UserRound size={16} />
                Utiliser comme artiste
              </button>
            </div>
            <p className="tag-hint">
              La chaîne peut être un diffuseur plutôt que l’interprète.
            </p>
          </>
        )}
        <label className="check-field">
          <input
            type="checkbox"
            checked={draft.useThumbnail}
            disabled={!draft.thumbnail}
            onChange={(e) => void toggleThumbnail(e.target.checked)}
          />
          {draft.thumbnail
            ? "Récupérer la miniature de la vidéo comme pochette"
            : "Aucune miniature fournie par la source"}
        </label>
        {draft.useThumbnail && draft.thumbnailError && !draft.local && (
          <p className="tag-hint warning" role="status">
            Miniature indisponible : {draft.thumbnailError} Le MP3 sera
            enregistré sans pochette si elle reste inaccessible.
          </p>
        )}
        <div className="tag-actions">
          <button
            type="button"
            className="secondary"
            onClick={() => void chooseImage()}
          >
            <ImagePlus size={16} />
            {draft.local
              ? "Changer l’image locale"
              : "Choisir une image locale"}
          </button>
          {draft.local && (
            <button
              type="button"
              className="text-button"
              onClick={() => patch({ local: null })}
            >
              <X size={14} />
              Retirer l’image locale
            </button>
          )}
        </div>
      </div>
    </fieldset>
  );
}
