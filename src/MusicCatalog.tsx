import { useId, useState } from "react";
import { ListMusic, Search } from "lucide-react";
import { errorMessage } from "./services/native";
import type {
  CatalogTrack,
  MusicCatalog as Catalog,
  PlaylistEntry,
} from "./types";
import { duration, plural } from "./utils";

type Choice = { source: PlaylistEntry; track: CatalogTrack };

export function MusicCatalog({
  catalog,
  search,
  busy,
  canDownload,
  onDownload,
  onAnalyze,
}: {
  catalog: Catalog;
  search: (query: string) => Promise<PlaylistEntry[]>;
  busy: boolean;
  canDownload: boolean;
  onDownload: (tracks: CatalogTrack[]) => void;
  onAnalyze: (choices: Map<string, CatalogTrack>) => void;
}) {
  const heading = useId();
  const [index, setIndex] = useState(0);
  const [results, setResults] = useState<PlaylistEntry[] | null>(null);
  const [choices, setChoices] = useState<Map<number, Choice>>(() => new Map());
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState("");
  const track = catalog.tracks[index];
  if (!track) return null;

  async function findSources() {
    setSearching(true);
    setError("");
    setResults(null);
    try {
      const current = catalog.tracks[index];
      if (!current) return;
      const query = [current.artist, current.title].filter(Boolean).join(" ");
      setResults(await search(Array.from(query).slice(0, 200).join("")));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setSearching(false);
    }
  }

  function choose(source: PlaylistEntry) {
    setChoices((previous) => {
      const next = new Map(previous);
      next.set(index, { source, track });
      return next;
    });
  }

  function analyzeChoices() {
    const sources = [...choices].sort(([first], [second]) => first - second);
    onAnalyze(
      new Map(sources.map(([, { source, track }]) => [source.url, track])),
    );
  }

  const current = choices.get(index);
  return (
    <section className="output-section music-catalog" aria-labelledby={heading}>
      <div className="section-title">
        <h2 id={heading}>{catalog.title}</h2>
        <a href={catalog.url} target="_blank" rel="noreferrer">
          Ouvrir le catalogue
        </a>
      </div>
      {catalog.partial && (
        <p className="hint">Le service a renvoyé une partie des titres.</p>
      )}
      <div className="library-toolbar">
        <button type="button" className="primary" disabled={!canDownload || busy || searching}
          onClick={() => onDownload(catalog.tracks)}>
          <ListMusic size={18} aria-hidden="true" />
          {catalog.tracks.length > 1
            ? catalog.partial ? "Télécharger les titres disponibles" : "Télécharger la liste entière"
            : "Télécharger le titre"}
        </button>
        {catalog.tracks.length > 1 && (
          <button type="button" className="secondary" disabled={!canDownload || busy || searching}
            onClick={() => onDownload([track])}>
            Télécharger ce titre
          </button>
        )}
      </div>
      <p className="hint">Sources choisies automatiquement avec priorité à YouTube Music. La pochette est intégrée aux MP3 lorsqu’elle est disponible.</p>
      <p className="hint">
        Vous pouvez aussi vérifier et choisir une source manuellement.
      </p>
      <div className="music-catalog-controls">
        <label className="field">
          Titre à rechercher
          <select
            value={index}
            disabled={searching || busy}
            onChange={(event) => {
              setIndex(Number(event.target.value));
              setResults(null);
              setError("");
            }}
          >
            {catalog.tracks.map((entry, position) => (
              <option value={position} key={`${entry.url}-${position}`}>
                {entry.title}
                {entry.artist && ` · ${entry.artist}`}
                {choices.has(position) && " · Source choisie"}
              </option>
            ))}
          </select>
        </label>
        <button
          type="button"
          className="secondary"
          disabled={searching || busy}
          onClick={() => void findSources()}
        >
          <Search size={18} aria-hidden="true" />
          {searching ? "Recherche en cours…" : "Chercher des sources YouTube"}
        </button>
      </div>
      {track.duration != null && (
        <p className="hint">
          Durée du titre d’origine · {duration(track.duration)}
        </p>
      )}
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
      {results?.length === 0 && (
        <p role="status">Aucune source trouvée pour ce titre.</p>
      )}
      {results && results.length > 0 && (
        <ul className="music-catalog-results">
          {results.map((source) => {
            const picked = current?.source.url === source.url;
            const claimed = [...choices].some(
              ([item, choice]) =>
                item !== index && choice.source.url === source.url,
            );
            return (
              <li className="task-row" key={source.url}>
                <div className="task-content">
                  <a href={source.url} target="_blank" rel="noreferrer">
                    {source.title}
                  </a>
                  <div className="task-meta">
                    {source.creator && <span>{source.creator}</span>}
                    {source.duration != null && (
                      <span>{duration(source.duration)}</span>
                    )}
                  </div>
                </div>
                <button
                  type="button"
                  className="secondary"
                  aria-label={`Choisir ${source.title}`}
                  disabled={
                    busy ||
                    picked ||
                    claimed ||
                    (!current && choices.size >= 25)
                  }
                  onClick={() => choose(source)}
                >
                  {picked
                    ? "Source choisie"
                    : claimed
                      ? "Déjà associée"
                      : "Choisir"}
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {current && (
        <button
          type="button"
          className="text-button"
          disabled={busy}
          onClick={() =>
            setChoices((previous) => {
              const next = new Map(previous);
              next.delete(index);
              return next;
            })
          }
        >
          Retirer la source de ce titre
        </button>
      )}
      {choices.size > 0 && (
        <div className="result-footer">
          <span role="status">
            {plural(choices.size, "source choisie", "sources choisies")}
          </span>
          <button
            type="button"
            className="primary"
            disabled={busy || searching}
            onClick={analyzeChoices}
          >
            <ListMusic size={18} aria-hidden="true" />
            Analyser les sources choisies
          </button>
        </div>
      )}
    </section>
  );
}
