# cardledger_ui

CardLedger UI — the web interface of [CardLedger](https://github.com/gab-25/cardledger_core), as a React
single-page app: collection, sale listings, card database, shipments, sync, profile and the camera scan.

cardledger_core serves the built app (same origin, same login: `index.html` for every page URL, assets under
`/static/ui/`) and does the work through its JSON API under `/api/`.

### Scanning

Hold a card up to the computer's webcam: it is recognised, matched against the card catalog (Cardmarket + Scryfall) and added to a draft you
review and save into the collection.

- **No page reloads**: start, camera, confirm/search and review all happen in one page.
- **Auto-shoot**: with **Auto** on, the camera shoots by itself when a card fills the box, is in focus and is held
  still; after each shot it waits for the box to be empty before the next card. The shutter always works too.
- One card at a time: an uncertain card opens the confirm panel over the camera right away.

The scan screens use the API under `/api/scan/` — see
[gab-25/cardledger_core#10](https://github.com/gab-25/cardledger_core/issues/10) for the contract.

## Structure

- `src/App.tsx` — the routes: the pages of a game live under `/<game>/` (`/mtg/`, `/pokemon/sale`, `/<game>/scan/…`; an item or listing
  opened under another game's URL moves to its own game), the global ones (`/shipments/…`, `/sync/`, `/account/`,
  `/login/`) have no prefix
- `src/pages/` — one component per page; `src/layout/` — sidebar with counters and user card
- `src/api/` — typed client of `/api/`, one module per area (session cookie + Django CSRF; DRF errors
  `{"detail", "code"}` or field messages kept by field; `not_authenticated` → login, `closed` session → Collection;
  photo uploads retried with the same `capture_id`)
- `src/actions.ts` — `useAction`: a form post of a page (messages, reload of every query, errors)
- `src/notifications.tsx` — the message list of every page (like Django's messages: shown on this page, or on the
  next one after an action that navigates)
- `src/components/` — `DataTable` (every table, on [TanStack Table](https://tanstack.com/table); filtering and
  pagination happen on the server), `Field`, `Pager`, `Badge`, `StatTile`, icons, and the scan components
- `src/format.ts` — numbers and dates as Django's templates wrote them (en-us, Europe/Rome)
- Data comes through [TanStack Query](https://tanstack.com/query).
- `src/autoscan/` — `analyze.ts` (edges, sharpness, motion of the guide region), `machine.ts` (when to shoot),
  `useAutoscan.ts` (the loop), `config.ts` (thresholds)
- `src/camera/` — rear camera stream and cropping the photo to the on-screen guide
- `src/screens/` — the scan: Start, Camera (the webcam) and Review

The look is `src/styles/app.css` (design tokens and components); `src/styles/scan.css` adds the scan screens.

## Development

```bash
npm install
npm test            # Vitest
npm run typecheck
```

Copy `.env.example` to `.env` if you need another backend (`DJANGO_URL`, default `http://127.0.0.1:8000`; e.g. production) or port
(`VITE_PORT`, default 5173).

Run cardledger_core (`uv run python manage.py runserver` in its checkout), then:

```bash
npm run dev
```

and open http://localhost:5173/. Vite serves every page with live reload and forwards `/api/`, `/admin/` and
`/static/` to Django, so the whole site works from that address.

The camera needs HTTPS or `localhost`: the Vite address works as it is.

To try the production setup instead (Django serving the build, as in the Docker image), run `npm run build` and
start Django with `UI_APP_DIR` pointing at `dist/`.

### Tuning auto-shoot

Open the camera with `?debug=1` (e.g. `/scan/<session>/?debug=1`) to see the live phase and metrics: `edges`
(card in the box), `sharp` (focus) and `motion` (stillness). Adjust the thresholds in `src/autoscan/config.ts`.

## Release

cardledger_core includes this repo as a git submodule and builds the UI itself. To ship a version, tag it here
(`vX.Y.Z`) and point the submodule in cardledger_core at that commit.
