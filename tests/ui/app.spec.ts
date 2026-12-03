import { test, expect } from '@playwright/test';
test('navigation, liens invalides et absence de débordement',async({page},testInfo)=>{
  const errors:string[]=[];page.on('pageerror',error=>errors.push(error.message));
  await page.goto('/');
  if(testInfo.project.name==='text-zoom') await page.evaluate(()=>{document.documentElement.style.zoom='1.3';});
  await expect(page.getByRole('heading',{name:'Un lien. Votre prochain fichier.'})).toBeVisible();
  await page.getByLabel('Vos liens audio ou vidéo').fill('file:///C:/secret');
  await page.getByRole('button',{name:'Analyser les liens'}).click();
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(page.getByRole('navigation')).toBeVisible();
  await page.screenshot({path:`test-results/${testInfo.project.name}-home.png`,fullPage:true});
  for(const label of ['Téléchargements','Bibliothèque','Historique','Paramètres','À propos']) {
    await page.getByRole('button',{name:label,exact:true}).click();
    expect(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth)).toBeTruthy();
  }
  expect(errors).toEqual([]);
});
test('formulaire utilisable au clavier',async({page})=>{
  await page.goto('/');
  await expect(page.getByRole('heading',{name:'Un lien. Votre prochain fichier.'})).toBeVisible();
  await page.keyboard.press('Tab');await expect(page.getByText('Aller au contenu')).toBeFocused();
  await page.getByLabel('Vos liens audio ou vidéo').focus();
  await page.keyboard.type('https://vimeo.com/123');
  await page.keyboard.press('Tab');await expect(page.getByRole('button',{name:'Analyser les liens'})).toBeFocused();
  await page.keyboard.press('Enter');await expect(page.getByRole('alert')).toContainText('application Windows');
});

test("bibliothèque avec un média de test, sélection au clavier et texte agrandi", async ({ page }, testInfo) => {
  await page.addInitScript(() => {
    Object.assign(window, {
      isTauri: true,
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        invoke: async (command: string) => {
          if (command === "get_settings") {
            return { destination: "D:\\Musique", audioFormat: "mp3", videoFormat: "mp4", mp3Bitrate: 192, concurrency: 2, metadata: true };
          }
          if (command === "get_tasks") {
            return [{
              id: "exemple",
              status: "completed",
              createdAt: 1,
              path: "D:\\Musique\\Été à Namur.mp3",
              request: { kind: "audio", format: "mp3", bitrate: 192, title: "Été à Namur" },
              details: { creator: "Enregistrement de test", duration: 180 },
            }];
          }
          if (command === "plugin:event|listen") return 1;
          if (command === "export_playlist") return true;
          return [];
        },
      },
    });
  });
  await page.goto("/");
  if (testInfo.project.name === "text-zoom") {
    await page.evaluate(() => { document.documentElement.style.zoom = "1.3"; });
  }
  await page.getByRole("button", { name: "Bibliothèque", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Été à Namur" })).toBeVisible();
  const checkbox = page.getByRole("checkbox", { name: "Inclure Été à Namur dans la playlist" });
  await checkbox.focus();
  await page.keyboard.press("Space");
  await expect(checkbox).toBeChecked();
  await expect(page.getByText("1 fichier sélectionné")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.screenshot({ path: `test-results/${testInfo.project.name}-bibliotheque.png`, fullPage: true });
  await page.getByRole("button", { name: "Exporter en M3U8" }).click();
  await expect(page.getByText("Playlist M3U8 enregistrée.")).toBeVisible();
});

test("catalogue musical, choix de la source au clavier et texte agrandi", async ({ page }, testInfo) => {
  const catalogUrl = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
  await page.addInitScript((url) => {
    Object.assign(window, {
      isTauri: true,
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        invoke: async (command: string) => {
          if (command === "get_settings")
            return { destination: "D:\\Musique", audioFormat: "mp3", videoFormat: "mp4", mp3Bitrate: 192, concurrency: 2, metadata: true };
          if (command === "plugin:event|listen") return 1;
          if (command === "import_music_catalog")
            return { url, title: "Catalogue de validation", partial: false, tracks: [{ url, title: "Titre de validation avec un nom plus long", artist: "Artiste de validation", duration: 260 }] };
          if (command === "search_music")
            return [{ id: "example", url: "https://www.youtube.com/watch?v=3YrKrmI3f3M", title: "Version originale avec un titre de résultat nettement plus long pour contrôler les retours à la ligne", creator: "Source de validation", duration: 260 }];
          return [];
        },
      },
    });
  }, catalogUrl);
  await page.goto("/");
  if (testInfo.project.name === "text-zoom") {
    await page.evaluate(() => { document.documentElement.style.zoom = "1.3"; });
  }
  await page.getByLabel("Vos liens audio ou vidéo").fill(catalogUrl);
  await page.getByRole("button", { name: "Analyser les liens" }).click();
  await page.getByRole("button", { name: "Chercher des sources YouTube" }).press("Enter");
  await page.getByRole("button", { name: /Choisir Version originale/ }).press("Enter");
  await expect(page.getByText("1 source choisie")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.getByRole("region", { name: "Catalogue de validation" })
    .screenshot({ path: `test-results/${testInfo.project.name}-catalogue.png` });
});
