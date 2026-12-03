import { useEffect, useRef, useState } from "react";
import { native } from "./services/native";
import type { CatalogTrack, MusicCatalog } from "./types";

const MAX_TRACKS = 5_000;

function copiedTracks(text: string): string[] {
  const links = text.trim().split(/\s+/).flatMap((token) => {
    const match = /^(?:spotify:track:|https:\/\/open\.spotify\.com\/(?:intl-[a-z]{2}\/)?track\/)([A-Za-z0-9]{22})(?:[/?#].*)?$/.exec(token);
    return match ? [`https://open.spotify.com/track/${match[1]}`] : [];
  });
  return links;
}

export function SpotifyPlaylistCompletion({
  catalog, disabled, onComplete,
}: {
  catalog: MusicCatalog;
  disabled: boolean;
  onComplete: (catalog: MusicCatalog) => void;
}) {
  const [text, setText] = useState("");
  const [message, setMessage] = useState("");
  const [working, setWorking] = useState(false);
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);

  async function complete() {
    const links = copiedTracks(text);
    if (!links.length || links.length > MAX_TRACKS) {
      setMessage("Collez entre 1 et 5 000 liens de titres Spotify.");
      return;
    }
    const available = new Map(catalog.tracks.map((track) => [track.url, track]));
    const missing = [...new Set(links)].filter((url) => !available.has(url));
    const imported: CatalogTrack[] = [];
    const controller = new AbortController();
    pending.current = controller;
    setWorking(true);
    let processed = 0;
    let failures = 0;
    try {
      while (processed < missing.length && !controller.signal.aborted) {
        setMessage(`Lecture des titres Spotify ${processed}/${missing.length}…`);
        const group = missing.slice(processed, processed + 4);
        const results = await Promise.allSettled(group.map(native.importCatalog));
        if (controller.signal.aborted) return;
        results.forEach((result, index) => {
          const track = result.status === "fulfilled" && result.value.tracks[0];
          if (!track || track.url !== group[index]) {
            failures += 1;
            return;
          }
          available.set(track.url, track);
          imported.push(track);
        });
        processed += group.length;
      }
      const copied = new Set(links);
      const wholeList = catalog.totalTracks === links.length && catalog.tracks.every((track) => copied.has(track.url));
      const tracks = wholeList
        ? links.flatMap((url) => available.get(url) ?? [])
        : [...catalog.tracks, ...imported].slice(0, MAX_TRACKS);
      setMessage(`${imported.length} titre(s) ajouté(s).${failures ? ` ${failures} lien(s) restent indisponibles.` : ""}`);
      onComplete({
        ...catalog,
        tracks,
        partial: failures > 0 || catalog.totalTracks !== tracks.length,
      });
    } finally {
      if (pending.current === controller) {
        pending.current = null;
        if (!controller.signal.aborted) setWorking(false);
      }
    }
  }

  return (
    <details>
      <summary>Compléter la playlist Spotify</summary>
      <p className="hint">Dans Spotify sur Windows, cliquez sur un titre de la liste, puis utilisez Ctrl+A et Ctrl+C. Collez ensuite les liens ci-dessous.</p>
      <label className="field">
        Liens des titres copiés depuis Spotify
        <textarea rows={3} maxLength={600_000} value={text}
          disabled={disabled || working} onChange={(event) => setText(event.target.value)} />
      </label>
      <button type="button" className="secondary" disabled={disabled || working || !text.trim()}
        onClick={() => void complete()}>
        Importer les liens copiés
      </button>
      {message && <p className="hint" role="status">{message}</p>}
    </details>
  );
}
