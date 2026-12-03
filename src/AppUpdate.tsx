import { useCallback, useEffect, useRef, useState } from "react";
import { Download } from "lucide-react";
import { desktop, errorMessage, native } from "./services/native";

export function AppUpdate({ showControls, busy }: { showControls: boolean; busy: boolean }) {
  const [version, setVersion] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [message, setMessage] = useState("");
  const [failed, setFailed] = useState(false);
  const startupCheck = useRef<ReturnType<typeof native.checkUpdate> | null>(null);

  const check = useCallback(async () => {
    setChecking(true);
    setMessage("");
    setFailed(false);
    try {
      const available = await native.checkUpdate();
      setVersion(available);
      if (!available) setMessage("Vous utilisez la dernière version disponible.");
    } catch (error) {
      setMessage(errorMessage(error));
      setFailed(true);
    } finally {
      setChecking(false);
    }
  }, []);

  useEffect(() => {
    if (!desktop) return;
    let active = true;
    setChecking(true);
    startupCheck.current ??= native.checkUpdate();
    void startupCheck.current.then(
      (available) => {
        if (active) {
          setVersion(available);
          setChecking(false);
        }
      },
      () => { if (active) setChecking(false); },
    );
    return () => { active = false; };
  }, []);

  async function install(versionToInstall: string) {
    setInstalling(true);
    setMessage("");
    setFailed(false);
    try {
      await native.installUpdate(versionToInstall);
    } catch (error) {
      setMessage(errorMessage(error));
      setFailed(true);
    } finally {
      setInstalling(false);
    }
  }

  if (!desktop || (!showControls && !version)) return null;
  return (
    <section className="notice app-update" aria-label="Mises à jour d’AudioForge">
      <Download size={18} aria-hidden="true" />
      {version && (
        <>
          <div>
            <strong>Mise à jour {version} disponible</strong>
            <div aria-live="polite">
              {installing
                ? "Téléchargement et vérification de la mise à jour…"
                : busy
                  ? "Attendez la fin des téléchargements ou des conversions."
                  : "AudioForge redémarrera après l’installation."}
            </div>
          </div>
          <button type="button" className="primary" disabled={busy || checking || installing}
            onClick={() => void install(version)}>
            Installer la mise à jour
          </button>
        </>
      )}
      {(!version || failed || showControls) && (
        <button type="button" className="secondary" disabled={checking || installing} onClick={() => void check()}>
          {checking ? "Vérification…" : "Vérifier les mises à jour"}
        </button>
      )}
      {message && <span role={failed ? "alert" : "status"}>{message}</span>}
    </section>
  );
}
