import { useState } from "react";
import {
  FileAudio2,
  Film,
  FolderOpen,
  LibraryBig,
  ListMusic,
  Pencil,
  Play,
  Search,
} from "lucide-react";
import { desktop, errorMessage, native } from "./services/native";
import { LibraryTagEditor } from "./LibraryTagEditor";
import type { Task } from "./types";
import { duration, formatLabel, plural } from "./utils";

const selectionLimit = 5000;
const editableAudio = /\.(mp3|flac|m4a|opus|ogg|wav)$/i;

export function MediaLibrary({
  tasks,
  notify,
}: {
  tasks: Task[];
  notify: (text: string, error: boolean) => void;
}) {
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState("all");
  const [selected, setSelected] = useState<string[]>([]);
  const [exporting, setExporting] = useState(false);
  const [editing, setEditing] = useState<Task | null>(null);
  const tracks = tasks
    .filter((task) => task.status === "completed" && task.path)
    .sort((a, b) => b.createdAt - a.createdAt);
  const trackIds = new Set(tracks.map((task) => task.id));
  const selection = selected.filter((id) => trackIds.has(id));
  const selectedIds = new Set(selection);
  const needle = searchText(query.trim());
  const visible = tracks.filter((task) => {
    const [title, artist] = credits(task);
    return (
      (kind === "all" || task.request.kind === kind) &&
      searchText(
        `${title} ${artist ?? ""} ${task.details?.playlist?.title ?? ""}`,
      ).includes(needle)
    );
  });

  async function exportPlaylist() {
    setExporting(true);
    try {
      if (await native.exportPlaylist(selection)) {
        notify("Playlist M3U8 enregistrée.", false);
      }
    } catch (error) {
      notify(errorMessage(error), true);
    } finally {
      setExporting(false);
    }
  }

  function open(id: string, folder = false) {
    void native
      .open(id, folder)
      .catch((error: unknown) => notify(errorMessage(error), true));
  }

  return (
    <div>
      <header className="page-heading">
        <h1>Bibliothèque</h1>
        <p>
          Retrouvez vos téléchargements et conversions terminés. Ouvrez-les dans
          votre lecteur Windows ou créez une playlist M3U8.
        </p>
      </header>
      {editing && (
        <LibraryTagEditor
          id={editing.id}
          fileTitle={credits(editing)[0]}
          close={() => setEditing(null)}
          saved={() => {
            setEditing(null);
            notify("Métadonnées enregistrées dans le fichier.", false);
          }}
        />
      )}
      {tracks.length === 0 ? (
        <div className="empty">
          <div className="empty-symbol">
            <LibraryBig size={30} />
          </div>
          <h2>Votre bibliothèque est vide.</h2>
          <p>
            Les fichiers terminés apparaîtront ici après un téléchargement ou
            une conversion.
          </p>
        </div>
      ) : (
        <>
          <div className="list-toolbar">
            <div className="search-input">
              <Search size={18} aria-hidden="true" />
              <input
                aria-label="Rechercher dans la bibliothèque"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder="Titre, artiste ou playlist…"
              />
            </div>
            <select
              aria-label="Type de média"
              value={kind}
              onChange={(event) => setKind(event.target.value)}
            >
              <option value="all">Tous les médias</option>
              <option value="audio">Pistes audio</option>
              <option value="video">Vidéos</option>
            </select>
          </div>
          <div className="library-toolbar">
            <p role="status">
              {plural(
                selection.length,
                "fichier sélectionné",
                "fichiers sélectionnés",
              )}
            </p>
            {selection.length > 0 && (
              <button
                type="button"
                className="secondary"
                disabled={exporting}
                onClick={() => setSelected([])}
              >
                Effacer la sélection
              </button>
            )}
            <button
              type="button"
              className="primary"
              disabled={!desktop || selection.length === 0 || exporting}
              onClick={() => void exportPlaylist()}
            >
              <ListMusic size={18} aria-hidden="true" />
              {exporting ? "Enregistrement…" : "Exporter en M3U8"}
            </button>
          </div>
          <p className="library-hint">
            Cochez les fichiers dans l’ordre de lecture souhaité.
          </p>
          {visible.length === 0 ? (
            <div className="empty">
              <h2>Aucun résultat</h2>
              <p>Modifiez la recherche ou le type de média.</p>
            </div>
          ) : (
            <div className="task-list">
              {visible.map((task) => {
                const [title, artist] = credits(task);
                const checked = selectedIds.has(task.id);
                return (
                  <article className="task-row library-row" key={task.id}>
                    <label className="library-pick">
                      <input
                        type="checkbox"
                        aria-label={`Inclure ${title} dans la playlist`}
                        checked={checked}
                        disabled={
                          !desktop ||
                          exporting ||
                          (!checked && selection.length >= selectionLimit)
                        }
                        onChange={(event) =>
                          setSelected(
                            event.target.checked
                              ? [...selection, task.id]
                              : selection.filter((id) => id !== task.id),
                          )
                        }
                      />
                    </label>
                    <span className="media-icon" aria-hidden="true">
                      {task.request.kind === "audio" ? (
                        <FileAudio2 size={22} />
                      ) : (
                        <Film size={22} />
                      )}
                    </span>
                    <div className="task-content">
                      <div className="task-heading">
                        <h2>{title}</h2>
                      </div>
                      <div className="task-meta">
                        {artist && <span>{artist}</span>}
                        <span>{formatLabel(task.request)}</span>
                        {task.details?.duration != null && (
                          <span>{duration(task.details.duration)}</span>
                        )}
                        {task.details?.playlist && (
                          <span>{task.details.playlist.title}</span>
                        )}
                      </div>
                    </div>
                    <div className="task-actions">
                      {task.request.kind === "audio" && editableAudio.test(task.path ?? "") && (
                        <button
                          type="button"
                          className="icon-button"
                          disabled={!desktop}
                          aria-label={`Modifier les métadonnées de ${title}`}
                          title="Modifier le titre, l’artiste et la pochette"
                          onClick={() => setEditing(task)}
                        >
                          <Pencil size={18} />
                        </button>
                      )}
                      <button
                        type="button"
                        className="icon-button"
                        disabled={!desktop}
                        aria-label={`Lire ${title}`}
                        title="Ouvrir dans le lecteur Windows"
                        onClick={() => open(task.id)}
                      >
                        <Play size={18} />
                      </button>
                      <button
                        type="button"
                        className="icon-button"
                        disabled={!desktop}
                        aria-label={`Ouvrir le dossier de ${title}`}
                        title="Ouvrir le dossier"
                        onClick={() => open(task.id, true)}
                      >
                        <FolderOpen size={18} />
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          )}
        </>
      )}
    </div>
  );
}

function credits(task: Task) {
  return [
    task.request.tags?.title || task.request.title,
    task.request.tags?.artist || task.details?.creator,
  ] as const;
}

function searchText(value: string) {
  return value.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase("fr");
}
