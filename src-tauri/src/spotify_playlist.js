(positionToRead => {
  const grid = document.querySelector('[data-testid="playlist-page"] [data-testid="playlist-tracklist"]');
  if (!grid) return null;
  const count = Number(grid.getAttribute("aria-rowcount")) - 1;
  const rows = [];
  let anchor = null;
  for (const row of grid.querySelectorAll('[data-testid="tracklist-row"]')) {
    const position = Number(row.closest("[aria-rowindex]")?.getAttribute("aria-rowindex")) - 1;
    if (!Number.isInteger(position) || position < 1) continue;
    if (positionToRead > 0 && (!anchor || Math.abs(position - positionToRead) < Math.abs(anchor.position - positionToRead))) {
      anchor = { position, row };
    }
    const title = row.querySelector('a[href*="/track/"]');
    const path = title?.pathname.match(/^\/(?:intl-[a-z]{2}\/)?track\/([A-Za-z0-9]{22})$/);
    if (!path || title.origin !== location.origin) {
      rows.push({ position });
      continue;
    }
    const artists = [...row.querySelectorAll('a[href*="/artist/"]')]
      .map((artist) => artist.textContent.trim()).filter(Boolean).join(",\u00a0");
    const cells = row.querySelectorAll('[role="gridcell"]');
    const time = cells[cells.length - 1]?.textContent.trim().match(/^(\d+):([0-5]\d)$/);
    rows.push({
      position,
      path: "/track/" + path[1],
      title: title.textContent.trim(),
      artists,
      seconds: time ? Number(time[1]) * 60 + Number(time[2]) : null,
    });
  }
  // Scroll a fraction of the viewport so successive virtualized rows overlap.
  for (let view = grid; view; view = view.parentElement) {
    if (view.clientHeight && view.scrollHeight > view.clientHeight + 20
      && /^(auto|scroll)$/.test(getComputedStyle(view).overflowY)) {
      if (positionToRead === 0) view.scrollTop = 0;
      else if (positionToRead > 0 && anchor && anchor.position !== positionToRead) {
        const bounds = anchor.row.getBoundingClientRect();
        const offset = (positionToRead - anchor.position) * bounds.height;
        view.scrollTop += bounds.top - view.getBoundingClientRect().top + offset - view.clientHeight * 0.4;
      } else if (positionToRead === null && rows.length) {
        view.scrollTop += Math.max(100, Math.floor(view.clientHeight * 0.55));
      }
      break;
    }
  }
  return { count, rows };
})
