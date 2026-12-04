import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  Media,
  Settings,
  Task,
  ToolInfo,
  ToolProgress,
  ToolSource,
} from "./types";

const mock = vi.hoisted(() => ({
  checkUpdate: vi.fn(),
  installUpdate: vi.fn(),
  waitForQueueSpace: vi.fn(),
  existingCatalogOutputs: vi.fn(),
  destinationSpace: vi.fn(),
  tasks: vi.fn(),
  settings: vi.fn(),
  tools: vi.fn(),
  toolSources: vi.fn(),
  installTools: vi.fn(),
  cancelToolsInstall: vi.fn(),
  subscribeTools: vi.fn(),
  subscribe: vi.fn(),
  analyze: vi.fn(),
  thumbnail: vi.fn(),
  chooseCover: vi.fn(),
  enqueue: vi.fn(),
  profiles: vi.fn(),
  saveProfile: vi.fn(),
  fileSizes: vi.fn(),
  retryFailed: vi.fn(),
  importLinks: vi.fn(),
  importCatalog: vi.fn(),
  searchMusic: vi.fn(),
  resolveMusic: vi.fn(),
  cancelMusicResolution: vi.fn(),
  exportPlaylist: vi.fn(),
  chooseLocalMedia: vi.fn(),
  existing: vi.fn(),
  duplicates: vi.fn(),
  removeDuplicates: vi.fn(),
  cancel: vi.fn(),
  retry: vi.fn(),
  remove: vi.fn(),
  open: vi.fn(),
  folder: vi.fn(),
  saveSettings: vi.fn(),
}));
vi.mock("./services/native", () => ({
  desktop: true,
  native: mock,
  errorMessage: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));
import { App } from "./App";
const settings: Settings = {
  destination: "C:\\Downloads",
  audioFormat: "mp3",
  videoFormat: "mp4",
  mp3Bitrate: 192,
  concurrency: 2,
  metadata: true,
};
const media: Media = {
  id: "one",
  url: "https://vimeo.com/123",
  title: "Enregistrement autorisé",
  creator: "Auteur",
  duration: 61,
  formats: [
    { id: "audio", ext: "m4a", height: null, audio: true, video: false },
  ],
  entries: [],
  isPlaylist: false,
};
function task(status: Task["status"]): Task {
  return {
    id: "one",
    request: {
      url: media.url,
      title: media.title,
      kind: "audio",
      format: "mp3",
      quality: 0,
      bitrate: 192,
      destination: settings.destination,
      metadata: true,
    },
    status,
    progress: 35,
    speed: 1024 * 1024,
    eta: 30,
    path: status === "completed" ? "C:\\Downloads\\test.mp3" : null,
    error: null,
    createdAt: 1700000000,
  };
}
const sources: ToolSource[] = [
  {
    repository: "yt-dlp/yt-dlp",
    version: "2026.10.26",
    url: "https://github.com/yt-dlp/yt-dlp/releases/download/2026.10.26/yt-dlp.exe",
    sha256: "a".repeat(64),
    size: 23575744,
    license: "GPL-3.0-or-later",
    files: ["yt-dlp.exe"],
  },
  {
    repository: "GyanD/codexffmpeg",
    version: "9.0.2",
    url: "https://www.gyan.dev/ffmpeg/builds/packages/ffmpeg-9.0.2-essentials_build.zip",
    sha256: "b".repeat(64),
    size: 114768076,
    license: "GPL-3.0-or-later",
    files: ["ffmpeg.exe", "ffprobe.exe"],
  },
];
const tool = (name: string, ready: boolean): ToolInfo => ({
  name,
  version: "1",
  ready,
  detail: ready ? "Intégrité SHA-256 vérifiée" : "Non installé",
});
const setupPanel = () =>
  screen.findByRole("region", { name: "Installer les composants multimédias" });
beforeEach(() => {
  HTMLDialogElement.prototype.showModal ??= function () { this.open = true; };
  HTMLDialogElement.prototype.close ??= function () { this.open = false; };
  vi.resetAllMocks();
  mock.checkUpdate.mockResolvedValue(null);
  mock.installUpdate.mockResolvedValue(undefined);
  mock.waitForQueueSpace.mockResolvedValue(true);
  mock.existingCatalogOutputs.mockResolvedValue([]);
  mock.destinationSpace.mockResolvedValue(100 * 1024 ** 3);
  mock.cancelMusicResolution.mockResolvedValue(undefined);
  mock.tasks.mockResolvedValue([]);
  mock.settings.mockResolvedValue(settings);
  mock.tools.mockResolvedValue([]);
  mock.toolSources.mockResolvedValue(sources);
  mock.subscribeTools.mockResolvedValue(() => {});
  mock.subscribe.mockResolvedValue(() => {});
  mock.analyze.mockResolvedValue(media);
  mock.enqueue.mockResolvedValue(task("queued"));
  mock.profiles.mockResolvedValue([]);
  mock.fileSizes.mockResolvedValue({});
  mock.existing.mockResolvedValue([]);
  mock.duplicates.mockResolvedValue([]);
  mock.saveSettings.mockResolvedValue(undefined);
});

describe("mise à jour d’AudioForge", () => {
  it("vérifie au démarrage et attend le clic avant d’installer", async () => {
    mock.checkUpdate.mockResolvedValue("0.1.2");
    render(<App />);
    expect(await screen.findByText("Mise à jour 0.1.2 disponible")).toBeVisible();
    expect(mock.checkUpdate).toHaveBeenCalledTimes(1);
    expect(mock.installUpdate).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Installer la mise à jour" }));
    expect(mock.installUpdate).toHaveBeenCalledWith("0.1.2");
  });

  it("laisse travailler hors ligne et permet de relancer la vérification", async () => {
    mock.checkUpdate.mockRejectedValueOnce(new Error("GitHub inaccessible"));
    render(<App />);
    await userEvent.click(screen.getByRole("button", { name: "À propos" }));
    expect(screen.queryByText("GitHub inaccessible")).not.toBeInTheDocument();
    mock.checkUpdate.mockResolvedValue("0.1.2");
    await userEvent.click(await screen.findByRole("button", { name: "Vérifier les mises à jour" }));
    expect(await screen.findByText("Mise à jour 0.1.2 disponible")).toBeVisible();
  });
});
async function analyzeLink(user: ReturnType<typeof userEvent.setup>) {
  await screen.findByLabelText("Vos liens audio ou vidéo");
  await user.type(screen.getByLabelText("Vos liens audio ou vidéo"), media.url);
  await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
}
describe("parcours natifs avec IPC simulé", () => {
  it("permet de préparer un média pendant la vérification des composants", async () => {
    let finishVerification!: (tools: ToolInfo[]) => void;
    mock.tools.mockReturnValue(
      new Promise<ToolInfo[]>((resolve) => {
        finishVerification = resolve;
      }),
    );
    const user = userEvent.setup();
    render(<App />);

    await analyzeLink(user);
    expect(await screen.findByText(media.title)).toBeVisible();
    expect(screen.getByText("Vérification des composants…")).toBeVisible();

    await act(async () => finishVerification([tool("deno", false)]));
    expect(await setupPanel()).toBeVisible();
    expect(screen.getByText(media.title)).toBeVisible();
  });

  it("met en file une liste musicale entière sans la limite du formulaire et inclut les pochettes", async () => {
    const user = userEvent.setup();
    const catalogUrl = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
    const cover = { kind: "thumbnail", url: "https://i.ytimg.com/vi/sky/hqdefault.jpg" };
    const tracks = Array.from({ length: 27 }, (_, index) => ({
      url: `${catalogUrl}/titre-${index}`, title: `Titre ${index}`, artist: "Artiste", duration: 200,
    }));
    mock.importCatalog.mockResolvedValue({ url: catalogUrl, title: "Catalogue complet", tracks, partial: false });
    mock.resolveMusic.mockImplementation(async (track: { title: string }) => ({
      ...media,
      url: `https://music.youtube.com/watch?v=${track.title.split(" ").at(-1)}`,
      music: { thumbnail: cover.url },
    }));
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), catalogUrl);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    await user.click(await screen.findByRole("button", { name: "Télécharger la liste entière" }));
    await user.click(await screen.findByRole("button", { name: "Lancer le téléchargement" }));
    await waitFor(() => expect(mock.enqueue).toHaveBeenCalledTimes(27));
    expect(mock.resolveMusic).toHaveBeenCalledTimes(27);
    expect(mock.enqueue).toHaveBeenNthCalledWith(27,
      expect.objectContaining({ url: "https://music.youtube.com/watch?v=26", destination: settings.destination, tags: { title: "Titre 26", artist: "Artiste", cover } }),
      false, expect.objectContaining({ playlist: { id: catalogUrl, title: "Catalogue complet" } }),
    );
    expect(await screen.findByText("27 tâches ajoutées à la file.")).toBeVisible();
  });
  it("poursuit la liste Spotify après un échec et conserve la cause dans le bilan", async () => {
    const user = userEvent.setup();
    const url = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
    mock.importCatalog.mockResolvedValue({
      url, title: "Playlist", partial: false,
      tracks: ["Premier titre", "Deuxième titre", "Troisième titre"].map((title, index) => ({
        url: `https://open.spotify.com/track/${String(index).padStart(22, "0")}`, title, artist: "Artiste", duration: 200,
      })),
    });
    mock.resolveMusic
      .mockRejectedValueOnce(new Error("Le moteur multimédia est indisponible."))
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce(media);
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), url);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    await user.click(await screen.findByRole("button", { name: "Télécharger la liste entière" }));
    const report = await screen.findByRole("alert");
    expect(report).toHaveTextContent("1 tâche ajoutée à la file");
    expect(report).toHaveTextContent("Sans source fiable (1) : Deuxième titre");
    expect(report).toHaveTextContent("Premier titre — Le moteur multimédia est indisponible.");
    expect(mock.enqueue).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ url: media.url, title: "Troisième titre" }),
      false, expect.objectContaining({ playlist: { id: url, title: "Playlist" } }),
    );
    await user.click(await screen.findByText("2 titres à vérifier"));
    mock.resolveMusic.mockResolvedValue(media);
    await user.click(screen.getByRole("button", { name: "Réessayer les titres restants" }));
    await waitFor(() => expect(mock.resolveMusic).toHaveBeenCalledTimes(5));
    expect(mock.resolveMusic.mock.calls.slice(3).map(([track]) => track.title))
      .toEqual(["Premier titre", "Deuxième titre"]);
    await waitFor(() => expect(screen.queryByText("2 titres à vérifier")).not.toBeInTheDocument());
  });

  it("complète par collage une playlist Spotify limitée à 100 titres", async () => {
    const user = userEvent.setup();
    const url = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
    const tracks = Array.from({ length: 168 }, (_, i) => ({
      url: `https://open.spotify.com/track/${String(i).padStart(22, "0")}`,
      title: `Titre Spotify ${i + 1}`,
      artist: "Artiste",
      duration: 200,
    }));
    mock.importCatalog.mockImplementation(async (link: string) => ({
      url: link, title: "Playlist Spotify", partial: link === url, totalTracks: 168,
      tracks: link === url ? tracks.slice(0, 100) : tracks.filter((track) => track.url === link),
    }));
    mock.resolveMusic.mockImplementation(async (track: { url: string }) => ({
      ...media,
      url: `https://music.youtube.com/watch?v=${track.url.split("/").at(-1)?.slice(-11)}`,
    }));
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), url);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    expect(await screen.findByText("100 titres importés sur 168.")).toBeVisible();
    await user.click(screen.getByText("Compléter la playlist Spotify"));
    await user.click(screen.getByRole("textbox", { name: "Liens des titres copiés depuis Spotify" }));
    await user.paste(tracks.map((track) => track.url + "?si=partage").join("\n"));
    await user.click(screen.getByRole("button", { name: "Importer les liens copiés" }));
    expect(await screen.findByRole("option", { name: "Titre Spotify 168 · Artiste" })).toBeInTheDocument();
    expect(mock.importCatalog).toHaveBeenCalledTimes(69);
    await user.click(screen.getByRole("button", { name: "Télécharger la liste entière" }));
    await user.click(await screen.findByRole("button", { name: "Lancer le téléchargement" }));
    expect(await screen.findByText("168 tâches ajoutées à la file.")).toBeVisible();
    expect(mock.enqueue).toHaveBeenCalledTimes(168);
  });

  it("alimente la file d’une liste de 3 000 titres et reprend après saturation pendant la navigation", async () => {
    const user = userEvent.setup();
    const url = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
    const tracks = Array.from({ length: 3000 }, (_, i) => ({
      url: `https://open.spotify.com/track/${String(i).padStart(22, "0")}`,
      title: `Titre ${i + 1}`, artist: "Artiste", duration: 200,
    }));
    mock.importCatalog.mockResolvedValue({ url, tracks, title: "Grande playlist", partial: false, totalTracks: 3000 });
    mock.resolveMusic.mockImplementation(async (track: { url: string }) => ({
      ...media,
      url: `https://music.youtube.com/watch?v=${track.url.split("/").at(-1)?.slice(-11)}`,
    }));
    const saturated = new Set<number>();
    let added = 0;
    mock.enqueue.mockImplementation(async () => {
      if (added % 500 === 0 && !saturated.has(added)) {
        saturated.add(added);
        throw { code: "QUEUE_FULL" };
      }
      added += 1;
      return task("queued");
    });
    let openSlot!: (value: boolean) => void;
    mock.waitForQueueSpace.mockReturnValueOnce(new Promise<boolean>((resolve) => { openSlot = resolve; }));
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), url);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    await user.click(await screen.findByRole("button", { name: "Télécharger la liste entière" }));
    const review = await screen.findByRole("dialog", { name: "Espace disque avant le téléchargement" });
    expect(review).toHaveTextContent(/3\s000/);
    expect(mock.resolveMusic).not.toHaveBeenCalled();
    await user.click(within(review).getByRole("button", { name: "Lancer le téléchargement" }));
    expect(await screen.findByText(/File pleine · En attente d’une place/)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Téléchargements" }));
    expect(screen.getAllByText(/File pleine · En attente d’une place/).filter((node) => !node.closest("[hidden]"))).toHaveLength(1);
    expect(mock.resolveMusic).toHaveBeenCalledTimes(1);
    await act(async () => openSlot(true));
    expect(await screen.findByText("3000 tâches ajoutées à la file.")).toBeVisible();
    expect(mock.resolveMusic).toHaveBeenCalledTimes(3000);
    expect(mock.waitForQueueSpace).toHaveBeenCalledTimes(6);
    expect(mock.enqueue).toHaveBeenCalledTimes(3006);
  }, 20_000);

  it("ignore 73 fichiers de catalogue avant de lancer les 27 recherches restantes", async () => {
    const user = userEvent.setup();
    const url = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
    const tracks = Array.from({ length: 100 }, (_, i) => ({
      url: `https://open.spotify.com/track/${String(i).padStart(22, "0")}`,
      title: `Titre ${i + 1}`, artist: "Artiste", duration: 200,
    }));
    mock.importCatalog.mockResolvedValue({ url, tracks, title: "Playlist", partial: false });
    mock.existingCatalogOutputs.mockResolvedValue(tracks.slice(0, 73).map((track) => track.url));
    mock.resolveMusic.mockImplementation(async (track: { url: string }) => ({
      ...media, url: `https://music.youtube.com/watch?v=${track.url.split("/").at(-1)?.slice(-11)}`,
    }));
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), url);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    await user.click(await screen.findByRole("button", { name: "Télécharger la liste entière" }));
    await user.click(await screen.findByRole("button", { name: "Lancer le téléchargement" }));
    expect(await screen.findByText("27 tâches ajoutées à la file. 73 fichiers existants ignorés.")).toBeVisible();
    expect(mock.existingCatalogOutputs).toHaveBeenCalledExactlyOnceWith(
      tracks, expect.objectContaining({ kind: "audio", format: "mp3" }),
    );
    expect(mock.resolveMusic).toHaveBeenCalledTimes(27);
    expect(mock.resolveMusic.mock.calls[0][0]).toEqual(tracks[73]);
    expect(mock.enqueue.mock.calls[0][2]).toEqual(expect.objectContaining({ catalogTrack: tracks[73].url }));
  });

  it("distingue les entrées répétées, les fichiers existants et les tâches déjà en file", async () => {
    const user = userEvent.setup();
    const url = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
    const tracks = ["Déjà enregistré", "Déjà en file"].map((title, index) => ({
      url: `https://open.spotify.com/track/${String(index).padStart(22, "0")}`,
      title, artist: "Artiste", duration: 200,
    }));
    mock.importCatalog.mockResolvedValue({
      url, tracks: [tracks[0], tracks[1], tracks[1]], title: "Playlist", partial: false,
    });
    mock.existingCatalogOutputs.mockResolvedValue([tracks[0].url]);
    mock.resolveMusic.mockResolvedValue(media);
    mock.enqueue.mockRejectedValueOnce({ code: "DUPLICATE" });
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), url);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    await user.click(await screen.findByRole("button", { name: "Télécharger la liste entière" }));
    expect(await screen.findByText(/1 fichier existant ignoré\. 1 entrée répétée dans la liste\. 1 titre déjà en file\./))
      .toBeVisible();
    expect(mock.resolveMusic).toHaveBeenCalledExactlyOnceWith(tracks[1]);
  });

  it("arrête la préparation pendant l’attente d’une place sans en ajouter ensuite", async () => {
    const user = userEvent.setup();
    const url = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
    mock.importCatalog.mockResolvedValue({ url, title: "Playlist", partial: false, tracks: [
      { url: "https://open.spotify.com/track/0000000000000000000000", title: "Premier titre", artist: "Artiste", duration: 200 },
    ] });
    mock.resolveMusic.mockResolvedValue(media);
    mock.enqueue.mockRejectedValueOnce({ code: "QUEUE_FULL" });
    let openSlot!: (value: boolean) => void;
    mock.waitForQueueSpace.mockReturnValueOnce(new Promise<boolean>((resolve) => { openSlot = resolve; }));
    mock.cancelMusicResolution.mockResolvedValue(undefined);
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), url);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    await user.click(await screen.findByRole("button", { name: "Télécharger le titre" }));
    await screen.findByText(/File pleine · En attente d’une place/);
    await user.click(screen.getByRole("button", { name: "Arrêter la préparation" }));
    expect(await screen.findByText(/Préparation arrêtée/)).toBeVisible();
    await act(async () => openSlot(true));
    expect(mock.enqueue).toHaveBeenCalledTimes(1);
  });

  it("charge automatiquement les pages restantes d’une playlist vidéo avant de la mettre en file", async () => {
    const user = userEvent.setup();
    const playlist = {
      ...media, id: "list", url: "https://www.youtube.com/playlist?list=PLdemo", isPlaylist: true, title: "Playlist",
      entries: [{ id: "one", url: "https://www.youtube.com/watch?v=one", title: "Premier", duration: 120 }],
      nextStart: 201,
    };
    const second = { id: "two", url: "https://www.youtube.com/watch?v=two", title: "Second", duration: 180 };
    mock.analyze.mockResolvedValueOnce(playlist).mockResolvedValueOnce({
      ...playlist, nextStart: null, entries: [second],
    });
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), playlist.url);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    await screen.findByText("Premier");
    await user.selectOptions(screen.getByLabelText("Format"), "flac");
    await user.click(screen.getByRole("button", { name: "Télécharger la liste entière" }));
    expect(await screen.findByText("2 tâches ajoutées à la file.")).toBeVisible();
    expect(mock.analyze).toHaveBeenLastCalledWith(playlist.url, 201);
    expect(mock.enqueue).toHaveBeenNthCalledWith(2, expect.objectContaining({ url: second.url }), false,
      expect.objectContaining({ playlist: { id: playlist.url, title: playlist.title } }),
    );
  });
  it("importe une playlist Spotify et met en file la source YouTube explicitement choisie", async () => {
    const user = userEvent.setup();
    const catalogUrl = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
    const source = "https://www.youtube.com/watch?v=3YrKrmI3f3M";
    mock.importCatalog.mockResolvedValue({
      title: "Playlist de test",
      url: catalogUrl,
      tracks: [{ title: "Skyward", artist: "Scott Buckley", duration: 260, url: "https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8" }],
      partial: false,
    });
    mock.searchMusic.mockResolvedValue([{ id: "skyward", url: source, title: "Skyward version originale", duration: 260 }]);
    mock.analyze.mockResolvedValue({ ...media, url: source, title: "Scott Buckley - Skyward [Audio]" });
    render(<App />);
    await user.type(await screen.findByLabelText("Vos liens audio ou vidéo"), catalogUrl);
    await user.click(screen.getByRole("button", { name: "Analyser les liens" }));
    await screen.findByRole("heading", { name: "Playlist de test" });
    expect(mock.importCatalog).toHaveBeenCalledWith(catalogUrl);
    expect(mock.enqueue).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Chercher des sources YouTube" }));
    expect(mock.searchMusic).toHaveBeenCalledWith("Scott Buckley Skyward");
    await user.click(await screen.findByRole("button", { name: "Choisir Skyward version originale" }));
    await user.click(screen.getByRole("button", { name: "Analyser les sources choisies" }));
    await user.click(await screen.findByRole("button", { name: "Ajouter aux téléchargements" }));
    expect(mock.enqueue).toHaveBeenCalledWith(
      expect.objectContaining({ url: source, destination: settings.destination, tags: expect.objectContaining({ title: "Skyward", artist: "Scott Buckley" }) }),
      false, expect.objectContaining({
        catalogTrack: "https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8", duration: 260,
      }),
    );
  });
  it("prépare les composants manquants puis reprend automatiquement la première analyse", async () => {
    mock.tools.mockResolvedValue([tool("yt-dlp", false)]);
    mock.installTools.mockResolvedValue([tool("yt-dlp", true)]);
    render(<App />);
    await analyzeLink(userEvent.setup());
    await screen.findByText(media.title);
    expect(mock.installTools).toHaveBeenCalledTimes(1);
    expect(mock.installTools.mock.invocationCallOrder[0]).toBeLessThan(
      mock.analyze.mock.invocationCallOrder[0]!,
    );
    expect(mock.analyze).toHaveBeenCalledWith(media.url);
  });
  it("retrouve les médias terminés et exporte les fichiers dans l'ordre de sélection", async () => {
    const user = userEvent.setup();
    const song = task("completed");
    const video = {
      ...song,
      id: "two",
      path: "C:\\Downloads\\film.mp4",
      request: { ...song.request, title: "Court métrage", kind: "video" as const, format: "mp4" },
    };
    mock.tasks.mockResolvedValue([
      { ...song, request: { ...song.request, tags: { title: "Été à Namur", artist: "Voix locale" } } },
      video,
      { ...task("failed"), id: "failed" },
    ]);
    mock.exportPlaylist.mockResolvedValue(true);
    mock.open.mockResolvedValue(undefined);
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.click(screen.getByRole("button", { name: "Bibliothèque" }));
    await user.click(screen.getByRole("checkbox", { name: "Inclure Court métrage dans la playlist" }));
    await user.type(screen.getByRole("textbox", { name: "Rechercher dans la bibliothèque" }), "ete");
    expect(screen.queryByRole("heading", { name: "Court métrage" })).toBeNull();
    expect(screen.queryByRole("heading", { name: media.title })).toBeNull();
    await user.click(screen.getByRole("checkbox", { name: "Inclure Été à Namur dans la playlist" }));
    await user.click(screen.getByRole("button", { name: "Lire Été à Namur" }));
    expect(mock.open).toHaveBeenCalledWith("one", false);
    await user.click(screen.getByRole("button", { name: "Exporter en M3U8" }));
    expect(mock.exportPlaylist).toHaveBeenCalledWith(["two", "one"]);
    expect(await screen.findByText("Playlist M3U8 enregistrée.")).toBeVisible();
  });
  it("enregistre un profil appliqué et transmet ses options à la conversion locale", async () => {
    const user = userEvent.setup();
    mock.saveProfile.mockImplementation(async (profile: unknown) => [profile]);
    mock.chooseLocalMedia.mockResolvedValue(task("queued"));
    render(<App />);
    await user.selectOptions(
      await screen.findByLabelText("Profil de sortie"),
      "default:2",
    );
    await user.type(screen.getByLabelText("Nom du profil"), "Archives");
    await user.click(
      screen.getByRole("button", { name: "Enregistrer le profil" }),
    );
    await waitFor(() =>
      expect(screen.getByLabelText("Profil de sortie")).toHaveValue(
        "user:Archives",
      ),
    );
    await user.click(
      screen.getByRole("button", { name: "Convertir un fichier local" }),
    );
    expect(mock.chooseLocalMedia).toHaveBeenCalledWith(
      expect.objectContaining({
        kind: "video",
        format: "mp4",
        quality: 1080,
        destination: settings.destination,
      }),
    );
  });

  it("place une liste TXT dans le formulaire sans lancer d’analyse", async () => {
    const user = userEvent.setup();
    mock.importLinks.mockResolvedValue(
      "https://vimeo.com/1\nhttps://vimeo.com/2",
    );
    render(<App />);
    await user.click(
      await screen.findByRole("button", { name: "Importer une liste TXT ou M3U" }),
    );
    expect(screen.getByLabelText("Vos liens audio ou vidéo")).toHaveValue(
      "https://vimeo.com/1\nhttps://vimeo.com/2",
    );
    expect(mock.analyze).not.toHaveBeenCalled();
  });

  it("relance les erreurs sélectionnées dans la file", async () => {
    const user = userEvent.setup();
    mock.tasks.mockResolvedValue([
      task("failed"),
      {
        ...task("interrupted"),
        id: "two",
        request: { ...task("interrupted").request, title: "Second média" },
      },
    ]);
    mock.retryFailed.mockResolvedValue({ restarted: 2, skipped: 0 });
    render(<App />);
    await user.click(
      await screen.findByRole("button", { name: "Téléchargements" }),
    );
    await user.click(
      screen.getByRole("checkbox", { name: /Sélectionner Enregistrement/ }),
    );
    await user.click(
      screen.getByRole("checkbox", { name: /Sélectionner Second/ }),
    );
    await user.click(
      screen.getByRole("button", { name: /Relancer les tâches sélectionnées/ }),
    );
    expect(mock.retryFailed).toHaveBeenCalledWith(["one", "two"]);
  });

  it("analyse puis transmet une tâche typée avec les options choisies", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.type(
      screen.getByLabelText("Vos liens audio ou vidéo"),
      media.url,
    );
    await user.click(
      screen.getByRole("button", { name: "Analyser les liens" }),
    );
    await screen.findByText(media.title);
    await user.selectOptions(screen.getByLabelText("Format"), "flac");
    const destination = "D:\\Musique\\Titres autorisés";
    mock.folder.mockResolvedValue(destination);
    await user.click(screen.getByRole("button", { name: "Changer de dossier" }));
    expect(await screen.findByText(destination)).toBeVisible();
    await user.click(
      screen.getByRole("button", { name: "Ajouter aux téléchargements" }),
    );
    await waitFor(() =>
      expect(mock.enqueue).toHaveBeenCalledWith(
        expect.objectContaining({
          url: media.url,
          format: "flac",
          kind: "audio",
          destination,
        }),
        false,
        { creator: media.creator, duration: media.duration },
      ),
    );
    expect(await screen.findByRole("status")).toHaveTextContent(
      "1 tâche ajoutée",
    );
  });
  it("propose BOSS sans artiste, puis écrit le crédit saisi et la miniature choisie", async () => {
    const user = userEvent.setup();
    const boss: Media = {
      ...media,
      url: "https://www.youtube.com/watch?v=b2daf17c",
      title: "BOSS",
      music: {
        channel: "Une chaîne",
        thumbnail: "https://i.ytimg.com/vi/b2daf17c/maxresdefault.jpg",
      },
    };
    mock.analyze.mockResolvedValue(boss);
    mock.thumbnail.mockResolvedValue("data:image/jpeg;base64,/9j/");
    render(<App />);
    await analyzeLink(user);
    const title = await screen.findByLabelText("Titre");
    expect(title).toHaveValue("BOSS");
    expect(screen.getByLabelText("Artiste")).toHaveValue("");
    expect(screen.getByLabelText("Compte de la source")).toHaveValue("Une chaîne");
    await user.click(
      screen.getByRole("checkbox", {
        name: "Récupérer la miniature comme pochette",
      }),
    );
    expect(await screen.findByAltText("Pochette retenue")).toHaveAttribute(
      "src",
      "data:image/jpeg;base64,/9j/",
    );
    await user.type(screen.getByLabelText("Artiste"), "Interprète");
    await user.click(
      screen.getByRole("button", { name: "Ajouter aux téléchargements" }),
    );
    await waitFor(() =>
      expect(mock.enqueue).toHaveBeenCalledWith(
        expect.objectContaining({
          title: "BOSS",
          tags: {
            title: "BOSS",
            artist: "Interprète",
            cover: { kind: "thumbnail", url: boss.music?.thumbnail },
          },
        }),
        false,
        expect.anything(),
      ),
    );
  });
  it("sépare « Artiste - Titre » et la chaîne seulement sur demande", async () => {
    const user = userEvent.setup();
    mock.analyze.mockResolvedValue({
      ...media,
      title: "Daft Punk - One More Time",
      music: { channel: "Diffuseur TV" },
    });
    render(<App />);
    await analyzeLink(user);
    await user.click(
      await screen.findByRole("button", { name: "Utiliser ces deux champs" }),
    );
    expect(screen.getByLabelText("Titre")).toHaveValue("One More Time");
    expect(screen.getByLabelText("Artiste")).toHaveValue("Daft Punk");
    await user.click(
      screen.getByRole("button", { name: "Utiliser comme artiste" }),
    );
    expect(screen.getByLabelText("Artiste")).toHaveValue("Diffuseur TV");
    await user.selectOptions(screen.getByLabelText("Format"), "flac");
    expect(screen.queryByLabelText("Artiste")).toBeNull();
    await user.click(
      screen.getByRole("button", { name: "Ajouter aux téléchargements" }),
    );
    await waitFor(() =>
      expect(mock.enqueue).toHaveBeenCalledWith(
        expect.objectContaining({ format: "flac", tags: null }),
        false,
        expect.anything(),
      ),
    );
  });
  it("affiche l’avertissement de pochette dans l’historique", async () => {
    mock.tasks.mockResolvedValue([
      {
        ...task("completed"),
        warning: "MP3 enregistré sans pochette : Ce média est introuvable.",
      },
    ]);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: /Historique/ }));
    expect(
      await screen.findByText(/MP3 enregistré sans pochette/),
    ).toBeInTheDocument();
  });
  it("respecte la désélection dans une playlist", async () => {
    mock.analyze.mockResolvedValue({
      ...media,
      isPlaylist: true,
      entries: [
        { id: "a", url: "https://vimeo.com/1", title: "Premier", duration: 10 },
        { id: "b", url: "https://vimeo.com/2", title: "Second", duration: 20 },
      ],
    });
    const user = userEvent.setup();
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.type(
      screen.getByLabelText("Vos liens audio ou vidéo"),
      media.url,
    );
    await user.click(
      screen.getByRole("button", { name: "Analyser les liens" }),
    );
    await screen.findByText("Premier");
    await user.click(screen.getByRole("checkbox", { name: /Second/ }));
    await user.click(
      screen.getByRole("button", { name: "Ajouter aux téléchargements" }),
    );
    await waitFor(() => expect(mock.enqueue).toHaveBeenCalledTimes(1));
    expect(mock.enqueue).toHaveBeenCalledWith(
      expect.objectContaining({ url: "https://vimeo.com/1" }),
      false,
      expect.objectContaining({
        playlist: { id: media.url, title: media.title },
      }),
    );
  });
  it("charge la suite sans resélectionner un média écarté ni dupliquer un alias", async () => {
    mock.analyze
      .mockResolvedValueOnce({
        ...media,
        isPlaylist: true,
        nextStart: 201,
        entries: [
          {
            id: "a",
            mediaKey: "vimeo:a",
            url: "https://vimeo.com/1",
            title: "Premier",
            duration: 10,
          },
        ],
      })
      .mockResolvedValueOnce({
        ...media,
        isPlaylist: true,
        entries: [
          {
            id: "a",
            mediaKey: "vimeo:a",
            url: "https://vimeo.com/1?alias=yes",
            title: "Alias",
            duration: 10,
          },
          {
            id: "b",
            mediaKey: "vimeo:b",
            url: "https://vimeo.com/2",
            title: "Second",
            duration: 20,
          },
        ],
      });
    const user = userEvent.setup();
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.type(
      screen.getByLabelText("Vos liens audio ou vidéo"),
      media.url,
    );
    await user.click(
      screen.getByRole("button", { name: "Analyser les liens" }),
    );
    await user.click(await screen.findByRole("checkbox", { name: /Premier/ }));
    await user.click(screen.getByRole("button", { name: /Charger la suite/ }));
    await screen.findByText("Second");
    expect(mock.analyze).toHaveBeenLastCalledWith(media.url, 201);
    expect(
      screen.getAllByRole("checkbox", { name: /Alias|Premier|Second/ }),
    ).toHaveLength(2);
    expect(
      screen.getByRole("checkbox", { name: /Alias|Premier/ }),
    ).not.toBeChecked();
    expect(screen.getByRole("checkbox", { name: /Second/ })).not.toBeChecked();
    expect(
      screen.queryByRole("button", { name: /Charger la suite/ }),
    ).not.toBeInTheDocument();
  });
  it("prévient qu’un fichier existe déjà et attend un choix explicite", async () => {
    const existing = {
      url: media.url,
      request: task("completed").request,
      path: "C:\\Downloads\\Enregistrement autorisé [one].mp3",
    };
    mock.existing.mockResolvedValue([existing]);
    const user = userEvent.setup();
    render(<App />);
    await analyzeLink(user);
    expect(
      await screen.findByText(
        "Fichier déjà présent dans ce format (MP3 192 kb/s)",
      ),
    ).toBeVisible();
    expect(mock.existing).toHaveBeenCalledWith([media.url]);
    await user.click(
      screen.getByRole("button", { name: "Ajouter aux téléchargements" }),
    );
    expect(mock.enqueue).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent(
      "a déjà été téléchargé dans ce format",
    );
    // Seul média sélectionné : l’ignorer n’ajouterait rien.
    expect(
      screen.queryByRole("button", { name: "Ignorer les fichiers existants" }),
    ).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Annuler" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    // Un autre format n’est pas un doublon : simple mention, pas de blocage.
    await user.selectOptions(screen.getByLabelText("Format"), "flac");
    expect(screen.getByText("Déjà téléchargé en MP3 192 kb/s")).toBeVisible();
    await user.selectOptions(screen.getByLabelText("Format"), "mp3");
    await user.click(
      screen.getByRole("button", { name: "Ajouter aux téléchargements" }),
    );
    await user.click(
      screen.getByRole("button", { name: "Télécharger quand même" }),
    );
    await waitFor(() =>
      expect(mock.enqueue).toHaveBeenCalledWith(
        expect.objectContaining({ url: media.url, format: "mp3" }),
        true,
        { creator: media.creator, duration: media.duration },
      ),
    );
  });
  it("ignore les fichiers existants d’une sélection sur demande", async () => {
    mock.analyze.mockResolvedValue({
      ...media,
      isPlaylist: true,
      entries: [
        { id: "a", url: "https://vimeo.com/1", title: "Premier", duration: 10 },
        { id: "b", url: "https://vimeo.com/2", title: "Second", duration: 20 },
      ],
    });
    mock.existing.mockResolvedValue([
      {
        url: "https://vimeo.com/1",
        request: { ...task("completed").request, url: "https://vimeo.com/1" },
        path: "C:\\Downloads\\Premier [aaaa].mp3",
      },
    ]);
    const user = userEvent.setup();
    render(<App />);
    await analyzeLink(user);
    await screen.findByText(
      "Fichier déjà présent dans ce format (MP3 192 kb/s)",
    );
    await user.click(
      screen.getByRole("button", { name: "Ajouter aux téléchargements" }),
    );
    await user.click(
      screen.getByRole("button", { name: "Ignorer les fichiers existants" }),
    );
    await waitFor(() => expect(mock.enqueue).toHaveBeenCalledTimes(1));
    expect(mock.enqueue).toHaveBeenCalledWith(
      expect.objectContaining({ url: "https://vimeo.com/2" }),
      false,
      expect.objectContaining({
        playlist: { id: media.url, title: media.title },
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent(
      "1 tâche ajoutée à la file. 1 fichier existant ignoré.",
    );
  });
  it("annule une tâche réelle via la commande dédiée", async () => {
    mock.tasks.mockResolvedValue([task("downloading")]);
    mock.cancel.mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.click(screen.getByRole("button", { name: "Téléchargements" }));
    expect(screen.getByRole("progressbar")).toHaveAttribute("value", "35");
    await user.click(
      screen.getByRole("button", { name: `Annuler ${media.title}` }),
    );
    await waitFor(() => expect(mock.cancel).toHaveBeenCalledWith("one"));
  });
  it("confirme le retrait d’historique et ne demande jamais la suppression du fichier", async () => {
    mock.tasks.mockResolvedValue([task("completed")]);
    mock.remove.mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.click(screen.getByRole("button", { name: "Historique" }));
    await user.click(
      screen.getByRole("button", { name: `Retirer ${media.title}` }),
    );
    expect(mock.remove).not.toHaveBeenCalled();
    expect(screen.getByText(/Le fichier sera conservé/)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Retirer" }));
    await waitFor(() => expect(mock.remove).toHaveBeenCalledWith("one"));
  });
  it("signale les doublons et ne touche aux fichiers qu’avec l’option cochée", async () => {
    const kept = task("completed");
    const copy = { ...task("completed"), id: "two", createdAt: 1600000000 };
    mock.tasks.mockResolvedValue([kept, copy]);
    mock.duplicates.mockResolvedValue(["two"]);
    mock.removeDuplicates.mockResolvedValue({
      removed: 1,
      recycled: 1,
      failed: 0,
    });
    const user = userEvent.setup();
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.click(screen.getByRole("button", { name: "Historique" }));
    expect(await screen.findByText("Doublon")).toBeVisible();
    await user.selectOptions(
      screen.getByLabelText("Filtrer les tâches par état"),
      "duplicates",
    );
    expect(screen.getAllByRole("article")).toHaveLength(1);
    await user.click(
      screen.getByRole("button", { name: "Supprimer les doublons (1)" }),
    );
    expect(mock.removeDuplicates).not.toHaveBeenCalled();
    expect(screen.getByText(/Retirer 1 doublon de l’historique/)).toBeVisible();
    const trash = screen.getByRole("checkbox", {
      name: /corbeille de Windows/,
    });
    expect(trash).not.toBeChecked();
    await user.click(trash);
    await user.click(
      screen.getByRole("button", { name: "Retirer et mettre à la corbeille" }),
    );
    await waitFor(() =>
      expect(mock.removeDuplicates).toHaveBeenCalledWith(true),
    );
    expect(await screen.findByRole("status")).toHaveTextContent(
      "1 doublon retiré de l’historique, 1 fichier placé dans la corbeille de Windows.",
    );
  });
  it("trie l’historique par titre ou par date", async () => {
    const titled = (id: string, title: string, createdAt: number): Task => ({
      ...task("completed"),
      id,
      createdAt,
      request: { ...task("completed").request, title },
    });
    mock.tasks.mockResolvedValue([
      titled("b", "Écho", 2),
      titled("a", "abeille", 1),
      titled("c", "Zèbre", 3),
    ]);
    const user = userEvent.setup();
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.click(screen.getByRole("button", { name: "Historique" }));
    const titles = () =>
      screen
        .getAllByRole("article")
        .map((row) => within(row).getByRole("heading").textContent);
    expect(titles()).toEqual(["Zèbre", "Écho", "abeille"]);
    await user.selectOptions(
      screen.getByLabelText("Trier les tâches"),
      "title",
    );
    expect(titles()).toEqual(["abeille", "Écho", "Zèbre"]);
    await user.selectOptions(
      screen.getByLabelText("Trier les tâches"),
      "oldest",
    );
    expect(titles()).toEqual(["abeille", "Écho", "Zèbre"]);
    await user.selectOptions(
      screen.getByLabelText("Trier les tâches"),
      "title-desc",
    );
    expect(titles()).toEqual(["Zèbre", "Écho", "abeille"]);
  });
  it("ne télécharge les composants qu’après accord explicite et suit la progression", async () => {
    mock.tools.mockResolvedValue([
      tool("yt-dlp", false),
      tool("ffmpeg", false),
    ]);
    let emit: (step: ToolProgress) => void = () => {};
    mock.subscribeTools.mockImplementation(
      async (callback: (step: ToolProgress) => void) => {
        emit = callback;
        return () => {};
      },
    );
    let finish: (list: ToolInfo[]) => void = () => {};
    mock.installTools.mockReturnValue(
      new Promise<ToolInfo[]>((resolve) => {
        finish = resolve;
      }),
    );
    const user = userEvent.setup();
    render(<App />);
    const panel = await setupPanel();
    expect(mock.installTools).not.toHaveBeenCalled();
    expect(panel).toHaveTextContent("www.gyan.dev");
    expect(panel).toHaveTextContent("109,5 Mo");
    expect(panel).toHaveTextContent("131,9 Mo au total");
    await user.click(
      within(panel).getByRole("button", { name: "Télécharger et vérifier" }),
    );
    expect(mock.installTools).toHaveBeenCalledTimes(1);
    expect(
      within(panel).getByRole("button", { name: "Installation en cours…" }),
    ).toBeDisabled();
    act(() =>
      emit({
        repository: "GyanD/codexffmpeg",
        stage: "download",
        received: 57384038,
        total: 114768076,
      }),
    );
    expect(within(panel).getByText("Téléchargement 50 %")).toBeVisible();
    await act(async () => finish([tool("yt-dlp", true), tool("ffmpeg", true)]));
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Composants installés et vérifiés.",
    );
    expect(
      screen.queryByRole("region", {
        name: "Installer les composants multimédias",
      }),
    ).not.toBeInTheDocument();
  });
  it("transmet l’annulation de l’installation et affiche l’échec", async () => {
    mock.tools.mockResolvedValue([tool("deno", false)]);
    let fail: (error: Error) => void = () => {};
    mock.installTools.mockReturnValue(
      new Promise<ToolInfo[]>((_, reject) => {
        fail = reject;
      }),
    );
    mock.cancelToolsInstall.mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(<App />);
    const panel = await setupPanel();
    await user.click(
      within(panel).getByRole("button", { name: "Télécharger et vérifier" }),
    );
    await user.click(
      within(panel).getByRole("button", { name: "Annuler l’installation" }),
    );
    expect(mock.cancelToolsInstall).toHaveBeenCalledTimes(1);
    await act(async () => fail(new Error("Téléchargement annulé.")));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Téléchargement annulé.",
    );
    expect(
      within(panel).getByRole("button", { name: "Télécharger et vérifier" }),
    ).toBeEnabled();
    expect(
      screen.queryByText("Composants installés et vérifiés."),
    ).not.toBeInTheDocument();
  });
  it("affiche un échec de sauvegarde sans annoncer de réussite", async () => {
    mock.saveSettings.mockRejectedValue(new Error("Disque inaccessible"));
    const user = userEvent.setup();
    render(<App />);
    await screen.findByLabelText("Vos liens audio ou vidéo");
    await user.click(screen.getByRole("button", { name: "Paramètres" }));
    await user.click(
      screen.getByRole("button", { name: "Enregistrer les préférences" }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Disque inaccessible",
    );
    expect(
      screen.queryByText("Préférences enregistrées sur cet ordinateur."),
    ).not.toBeInTheDocument();
  });
});
