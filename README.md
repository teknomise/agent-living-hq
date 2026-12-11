# Agent HQ — Command Center

**The Living Engineering Headquarters.** Interactive command center and spatial office floorplan for monitoring AI coding agents, rooms, tasks, session conversations, attention requests, and formal WorkItem reviews, in Industrial Intelligence style.

Frontend-only React + TypeScript + Vite application. The workspace renders a cloned seeded dataset; there is no backend server, no external API integration, and no runtime permission forwarding. Request-resolution, review, and messaging interactions are local simulations on in-memory application state.

## Run Locally

Prerequisites: Node.js.

1. Install dependencies:
   `npm install`
2. Start the development server:
   `npm run dev`

The app is served at `http://localhost:3000`. No environment variables or API keys are required. See `.env.example` for the (optional) template.

## Scripts

| Command | Purpose |
| --- | --- |
| `npm run dev` | Vite dev server on port 3000 |
| `npm run build` | Production build to `dist/` |
| `npm run preview` | Serve the production build |
| `npm run lint` | Type checking (`tsc --noEmit`) |
| `npm test` | Unit + state tests (`tsx --test tests/*.test.ts`) |

## Architecture

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for project structure, state ownership, conversation components, office rendering, design tokens, and conventions.
