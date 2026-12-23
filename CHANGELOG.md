# Changelog

All notable changes to this project are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.0.0-rc.50] - 2026-12-23

You can save an app as a file, send it to someone, and add one somebody sent
you. An app from a file is held to what it says it needs.

### Added

- **Share an app as a file.** An app's ⋯ menu has Share app…, which saves it as
  a `.conduitapp` file. It shows what the file will say the app can ask for,
  and warns you if the page seems to contain a key or something personal. Your
  data, answers, permissions and chats are never in the file.
- **Add an app from a file.** Use Add app from file… on the Apps page, or drop
  the file on the window. Before anything is added you see every site and
  ability the app can ask for, and its source. Adding allows nothing: the app
  still asks the first time it uses each one. On macOS you can share an app but
  not add one from a file yet.

### Security

- **An app from a file can only reach the sites it declared.** Any other site
  is blocked without asking, and it never gets any site or full web access,
  even if you turned that on for every page. The same goes for its page in a
  chat, except that there it may ask for one more site at a time.
- **A chat that holds somebody else's app asks every time** before the model
  runs a command, reads or changes files, opens a web page, uses the
  clipboard, memory or a connector, or acts in the browser, even under Full
  access. Text hidden in such a page could otherwise try to steer the model.
  Web search doesn't ask.

### Changed

- This version updates your database. Once it has run, rc.49 and older can't
  open the same profile.

## [1.0.0-rc.49] - 2026-12-21

A saved app open in its own window can now show notifications, answer a
keyboard shortcut from anywhere, stay on top of other windows and keep
running in the tray, each only after you allow it. You can also tell Conduit
whether a model accepts images.

### Added

- **Apps can ask to use your computer's notifications, shortcuts and tray.**
  An app says in its page which of these it wants and why, and the first time
  it uses one, a bar in its window asks you to Allow or Don't allow:
  - **Notifications**, at most one every 10 seconds;
  - **Keyboard shortcuts** that work in any program, up to five per app;
  - **Stay on top** of other windows;
  - **Tray icon**: closing the window hides the app and it keeps running
    until you choose Close from its tray icon.

  They work only in the app's own window. Allow covers one version, so an
  updated app asks again; Don't allow stays until you change it. The app's
  settings list them under Permissions, "This computer". Ask for any of them
  when you have a model build an app.
- **Choose whether a model accepts images.** Settings → Chat → Images has
  Automatic, Accepts images and Doesn't accept images for your default model.
  When an attached image says images for this model aren't supported yet, "It
  can see images" on it does the same. Useful for LM Studio, llama.cpp and
  other servers that don't say what a model can do.

### Fixed

- Turning your own branding off in Settings could leave its colours on
  screen.
- Changing the quick ask shortcut releases only that shortcut.

## [1.0.0-rc.48] - 2026-12-17

Ollama vision models that don't say "vision" in their name, such as
`qwen3.5:9b`, can now be sent images.

### Fixed

- **Images for Ollama vision models.** Conduit decided whether an Ollama
  model takes images from its name, so vision models such as `qwen3.5:9b`
  refused image attachments with "images for this model aren't supported
  yet" ([#424](https://github.com/runningpixels/conduit/issues/424)). Conduit
  now asks Ollama what each model can do and sends images to the models
  Ollama says see them. With an Ollama too old to say, the name decides, as
  before.
- The note under an attached image and what's actually sent now always
  agree. For OpenRouter, both now follow OpenRouter's own list of which
  models take images.

## [1.0.0-rc.47] - 2026-12-17

You can now change an app you've saved: it goes back to its chat, you ask
for changes there, and Update app applies them. Revert undoes an update.

### Added

- **Change app.** An app's header and its ⋯ menu have Change app, which
  opens the chat the app was made in, with its page open and the message
  box ready. If that chat was deleted, or the app is a starter app, a new
  chat named after the app is made with the app's page in it, along with the
  app's saved data and the websites you'd already allowed. From an app's own
  window, the main window opens on that chat.
- **Update app from the chat.** When the page in a chat is saved as an app,
  a bar over the page says so, with Open app. Once the page changes, an
  Update app button appears. The app only changes when you click it.
- **Revert an update.** The app's ⋯ menu has "Revert to v…", which goes
  back to the version before the last update. Reverting again undoes the
  revert. The app's name, icon and description stay as they are.

### Changed

- When the model edits a page that's saved as an app, it's told so, along
  with the names of the keys the app stores data under, so its changes keep
  your saved data working.
- A starter app you've changed is no longer replaced by the bundled version
  when you open it.

## [1.0.0-rc.46] - 2026-12-16

Empty chats no longer pile up as "Untitled chat", a reply that should have
made a document and didn't now says so, and updating no longer leaves a
copy of your data in the temp folder.

### Changed

- **Empty chats are removed.** A chat you open with New chat and leave
  without sending anything is deleted when you switch to another chat, and
  New chat reuses an empty chat instead of making another. On the first
  launch of this version, empty chats from before are removed. A chat with
  anything in it (a message, a name, a pin, an attached file, its own
  instructions) is always kept.

### Added

- **"Replied without making the document."** When you ask for a document or
  a change to one and the model answers without making it, a line under the
  reply says so, with a Retry button. Some models describe the page they
  are about to write and then stop.

### Fixed

- Asking for a new version of an open document ("make it in a new style",
  "start over", "another version") now lets the model write a new document,
  not only edit the open one.
- On Windows, each update left a full copy of your database in the temp
  folder (`%LOCALAPPDATA%\Temp`), because the check Conduit runs on a copy of
  your data before updating never closed that copy. The check now cleans up
  after itself, and copies left by earlier updates are removed when Conduit
  starts, once they are more than a day old.

## [1.0.0-rc.45] - 2026-12-15

Eleven new providers, including Azure OpenAI, Amazon Bedrock and Google Vertex
AI, and you can now edit an animation's scenes directly in its player.

### Added

- **Edit animation scenes.** Click the scene name in an animation's player
  to rename scenes and change how long each one lasts; the new total shows
  as you type. Asking in chat to "make scene 2 slower" now changes the
  second scene and stretches its movement to match.

- **Eight new providers** in Settings → Providers: Baseten, Requesty,
  Featherless, Hyperbolic, StepFun, and three hosted in Europe: Scaleway,
  OVHcloud AI Endpoints and Hetzner. Each takes its own API key; all but
  Featherless and Hyperbolic are priced from the bundled price snapshot.
- **Azure OpenAI.** Enter your resource's endpoint (any form the Azure portal
  shows, for example `https://my-resource.openai.azure.com`) and key, then
  type a deployment name as the model. Deployments of other models in Azure
  AI Foundry, such as DeepSeek or Llama, work the same way.
- **Amazon Bedrock.** Use a Bedrock API key and set your AWS region (for
  example `eu-west-1`) as the base URL. Current Claude models and the open
  models Bedrock serves in the OpenAI format (Mistral, DeepSeek, Qwen, GLM,
  Kimi, gpt-oss and others) are listed with prices. Llama, Nova and older
  Claude models are not supported yet.
- **Google Vertex AI.** Paste your service-account key file (JSON), or
  gcloud's application default credentials file, as the key; Conduit gets
  and renews Google access tokens itself. Gemini, Claude and the open models
  on Vertex (Llama, DeepSeek, Qwen, gpt-oss, Grok) are listed with prices.
  The location defaults to `global`; set another as the base URL.

### Fixed

- A saved key for any built-in provider is now refused when an agent tries to
  type it into a web page. Before, only some providers' keys were checked
  unless the provider was active.
- On Windows, keys longer than about 1,200 characters (such as a Google
  service-account key file) can now be saved; the Windows credential store
  cannot hold them in one entry, so they are split across several.

## [1.0.0-rc.44] - 2026-12-13

Animations are checked after they are written, and AI/ML API joins the
providers and web search services.

### Added

- **Animation check.** After the assistant writes an animation, Conduit plays
  it in the background and looks for text cut off at the edge of the stage,
  empty scenes, and moments that look different when played again. If it
  finds any, the assistant gets one automatic turn to fix them; an empty
  scene you asked for stays.
- **AI/ML API.** A new provider in Settings → Providers: one AI/ML API key
  gives chat models from many vendors. The model picker lists only its chat
  models, priced from the bundled price snapshot.
- **AI/ML API web search.** A new local search backend in Settings → Web
  search that uses an AI/ML API key, stored separately from the provider key.
  Each search is billed to that account, about a cent, and Conduit caps it at
  5 cents. Exa stays the default.

### Fixed

- French timestamps read "il y a 1 min" instead of "-1 min".

## [1.0.0-rc.43] - 2026-12-12

Ask for a whiteboard and Conduit draws one you can move around and edit:
sticky notes, flowcharts, mind maps and architecture diagrams.

### Added

- **Whiteboards.** Ask for a whiteboard, a flowchart, a mind map, a retro
  board or an architecture diagram, in any of Conduit's languages, and the
  assistant draws it in the document panel: boxes, sticky notes, frames and
  arrows, laid out for you. Ask for changes in the chat ("add a Finance
  branch") and only what you asked about changes.
- **Edit boards yourself.** Drag, resize and recolour items, double-click to
  type, draw arrows from an item's edge, and add sticky notes, boxes, text or
  frames from the toolbar, with undo and redo. Your changes save as you go,
  and the assistant sees what you changed, so it builds on your edits instead
  of undoing them. **Tidy up** lays the board out again.
- **Arrows around items.** Arrows go around cards instead of behind them.
- **Save a board** as a PNG or SVG picture, a Mermaid diagram or JSON, from
  the board's menu.
- **Open as whiteboard.** Mermaid flowcharts in a chat get a button that
  turns the diagram into a board you can edit.
- **Ask about part of a board.** Select items on a board and your next
  message is about just those items.
- **Board kinds.** Retros start with columns for what went well, what to
  improve and actions; mind maps spread their branches on both sides of the
  central idea.
- **Whiteboard on Home.** Pick **Whiteboard** under "Make something new" and
  describe the board.
- **An example board.** New profiles start with a mind map for planning a
  birthday party among the examples.

## [1.0.0-rc.42] - 2026-12-07

Ask for an animation and Conduit makes one you can play, scrub and, on
Windows, save as an MP4 video or an animated GIF.

### Added

- **Animations.** Ask for an animated explainer, motion graphics, a title
  sequence or a video, in any of Conduit's languages, and the assistant
  writes an animation instead of a still page: scenes of text, shapes and
  charts that move. It plays in the document panel with a player bar: play
  and pause, a scrubber, loop, and a mark for each scene that jumps to it.
  The same moment always looks the same, whether you play it, scrub to it or
  save it. Ask for changes in the chat ("make the second scene slower") and
  the animation is rewritten with its scenes kept.
- **Shapes for screens and phones.** 16:9 unless you ask for square (1:1) or
  vertical (9:16).
- **Save as video (Windows).** **Save as video** in the player bar saves the
  animation as an MP4 at its full size (1920×1080 for 16:9) or as a looping
  animated GIF (up to 960 pixels on the long side, 15 frames a second). It renders on
  your computer in the background, with progress and Stop, for animations
  up to 120 seconds. On macOS and Linux animations play, but can't be saved
  as video yet.
- **Animation on Home.** Pick **Animation** under "Make something new" and
  describe what it should show.
- **An example animation.** New profiles start with an animation of the
  water cycle among the examples.

### Changed

- Chat settings open as a dialog, like the model picker.

## [1.0.0-rc.41] - 2026-11-30

Chats can run commands in your project folder: tests, builds, git and dev
servers, with an Undo for what a turn changed.

### Added

- **Commands in chat.** Give a chat a working folder, turn on "Let chats run
  commands" in Settings → Computer, and pick a level with the new **Commands**
  button under the message box. The assistant then runs commands in that
  folder (tests, builds, linters, git, scripts) in PowerShell on Windows or
  your shell on macOS and Linux. Each command shows in the reply with its
  output and exit code, and stays there after a reload.
- **Three levels per chat.** **Ask first**: every command waits for your OK.
  **Work in this folder**: on Windows, commands run on their own in a sandbox
  that can change files only in the folder and has almost no network access. **Full
  access**: no sandbox and no asks, with a red notice above the message box
  while it's on. Risky commands (deleting folders, `git reset --hard`, force
  pushes) always ask, and after the assistant reads a web page, a search
  result or a connector's reply, the rest of that turn asks again and stays in
  the sandbox.
- **Internet when a command needs it.** A command that installs packages or
  pulls from git asks to run outside the sandbox with internet. **Always
  allow** saves a rule such as `npm install *` for the folder, and the
  Commands menu lists the folder's rules so you can add or remove them.
- **Undo a turn's changes.** Under a reply that changed files in the folder,
  **Changed N files** lists them with a diff for each, and **Undo** puts them
  back (Redo too). A file you edited since is left alone and named. Conduit
  keeps its own copies for this; it doesn't use git.
- **Background commands.** Dev servers and watchers run in the background: a
  **Running** list above the message box shows each one with its output and
  Stop. The assistant can read their output or stop them. They stop when you
  delete the chat or quit Conduit.

### Fixed

- **Stopping a command is instant on Windows.** Ending a command's processes
  took about 10 seconds on some machines.

### Known issues

- macOS and Linux have no sandbox yet, so every command there that changes
  something asks first.
- Changes a background command makes after its turn ended aren't in that
  turn's Undo.

## [1.0.0-rc.40] - 2026-11-26

Installable apps: put an app you made in Conduit on your computer, with its
own icon and window.

### Added

- **Install apps on your computer.** An app's ⋯ menu has "Install as app…":
  it gets its own entry in the Start menu (Windows), Applications (macOS) or
  your app menu (Linux), and a desktop shortcut if you like, with its own
  icon. It opens straight into its own window, whether Conduit is running or
  not, and works offline when the app does. Edits reach the installed app
  without reinstalling. "Remove from computer" takes the entries away; deleting
  the app or uninstalling Conduit does too. You can also install while saving
  a page as an app.
- **Apps in their own window.** "Open in its own window" shows any app on its
  own, without the rest of Conduit; on Windows it gets its own taskbar button,
  which you can pin. "Open in Conduit" goes back to the main window.

### Fixed

- The "Clear stored data" dialog showed `{name}` instead of the app's name.

## [1.0.0-rc.39] - 2026-11-25

Scheduled tasks: a page for everything that runs on its own, and tasks you can
set up by asking in a chat.

### Added

- **Scheduled tasks.** A new Scheduled page on the rail lists everything that
  runs on its own: tasks, your agents' routines and scheduled workflows, with
  Run now, Pause, Edit and the last result. "New task" asks for a name,
  instructions, an agent (or none) and a model, and when: daily, weekdays,
  chosen days of the week, a day of the month, every few hours, once, or when
  a file or feed post arrives. Six templates fill the form in. Each run lands
  as a new chat you can reply to (marked with a clock in the history list),
  or as a document or file. Runs happen while Conduit is open, including from
  the tray, and can only do what you approved when you set the task up.
- **Set up in chat.** Ask in any chat ("every weekday at 8, brief me on AI
  news") and the assistant drafts the task on a card you confirm, edit in the
  form or cancel. It can also list the tasks you have. A task that runs again
  sees its last result, so "Watch a page" can tell you what changed.

### Fixed

- **The assistant knows your local time.** Its clock tool gave only UTC, so
  "today at 9:58" could be read as already past; it now gives your own time,
  date and time zone too.

### Security

- **`cookie` 0.18.3** (#365), for RUSTSEC-2026-0594: private cookie nonces
  could repeat in processes that fork. Conduit does not fork; updated to keep
  the audit clean.

## [1.0.0-rc.38] - 2026-11-22

Twelve more providers, 35 in all, including three servers that run on your own
machine.

### Added

- **Twelve more providers.** Perplexity (Agent API), Hugging Face, Vercel AI
  Gateway, Ollama Cloud, Nebius, Chutes, SiliconFlow, Venice AI and Cohere
  take a key in Settings → Providers. llama.cpp, vLLM and Jan connect to
  their local servers on the default ports, with no key, and stay available
  in local-only mode. Vercel, Chutes and Venice show prices in the model
  picker, and Hugging Face, Chutes, Vercel and Venice say which models take
  images.

### Security

- **`url` 2.5.9** (#363), for RUSTSEC-2026-0592: a deeply nested `blob:` URL
  could overflow the stack in `Url::origin()`.

## [1.0.0-rc.37] - 2026-11-21

Everything you have made is on one Artifacts page, Home starts with what you
want to make, and the rail is shorter: Inbox, Agents and Workflows are one
Agents item.

### Added

- **An Artifacts page** (#361). Every page, app, deck, document, sheet, image
  and code file you have made, from every chat, in one place under Chats on
  the rail. Tabs by kind (All, Pages, Decks, Documents, Sheets, Images) with
  counts, a search field, sort by Recent or Name, and a grid or list view.
  Opening one takes you to it: a deck to Slides, a draft to Writing, an app to
  Apps, anything else to its chat.
- **Make tiles on Home** (#361). Home asks "What are we making?" above six
  tiles: Page, App, Deck, Document, Sheet and Image. Pick one, describe it, and
  the chat starts already knowing what to make (a deck opens Slides, a
  document opens Writing). Pick up has an "All artifacts" link.

### Changed

- **One Agents item on the rail** (#361). Inbox, Agents and Workflows are
  tabs of a single Agents button: Needs you, Agents and Workflows. It opens on
  Needs you when something is waiting, otherwise on the tab you used last; its
  badge shows how many agents are running, or a dot when something waits or a
  workflow has new results. Ctrl+6/7/8 and the command palette still go
  straight to each page.
- **A shorter rail** (#361). Home · Chats, Artifacts, Slides, Writing · Apps ·
  Agents · Context · Settings. Manage moved into Apps. On a phone-sized window
  the tab bar is Home, Chats, Artifacts and Agents; the rest is under More.
- **Tabs that look like tabs** (#361). The Context and Agents tab strips show
  each page's icon, sit on a baseline, and underline the open tab in the
  accent.

### Removed

- **Areas and Try ideas on Home** (#361). The make tiles replace them; ideas
  stay one step away in the command palette's Ideas gallery.

## [1.0.0-rc.36] - 2026-11-20

Chat fits a narrow window, and picking a model is a dialog you can sort by
price.

### Added

- **A model picker dialog** (#357). The model picker opens a dialog with a
  search field, a provider list down the side, and Model, Input and Output
  columns showing each model's price per 1M tokens. Sort by Name or Price
  (click again to flip); sorted by price, every provider's models merge into
  one list. Refresh list asks the providers again. Retry ▾ opens the same
  dialog.

### Changed

- **The model list is kept for the session** (#357). Every picker shares one
  list, so reopening it is instant, and each provider's models appear as soon
  as that provider answers instead of waiting for the slowest. Only providers
  you can use are listed: one with a saved key, a running local server, or the
  one the chat already uses. Providers without a key are no longer asked for
  models.
- **Chat in a narrow window** (#356, #357). Under 520px wide, Web, Research
  and Browser move into the "+" menu as switches (one that is on shows as a
  chip above the input), the microphone and Send share one spot, and a reply's
  actions are Copy, Retry and a ⋯ menu holding Read aloud, Fork, Delete and
  the token usage. The model picker shows the model without its vendor prefix,
  the default folder chip drops "(default)", and the status line leaves out
  the chat's model and "online" so it stays on one row; the full details stay
  in tooltips and popovers.

### Fixed

- **Folder and skill chips are cut less** (#356). A chip name now has room for
  a folder name plus "(default)", where "Chrome Downloads (default)" used to
  end in "(defa…".

## [1.0.0-rc.35] - 2026-11-18

A workflow can keep its own browsing pace again, and after an update the app
now says what changed.

### Fixed

- **Saving a workflow with its own browsing pace** (#351). Choosing a pace on
  a workflow's Start panel failed with `Unknown setting "browserPace"`, so
  that choice from rc.34 could not be kept. It saves now.

### Added

- **The run page shows the browser's wait** (#351). While a workflow step's
  browser waits before opening a page, the step says so, for example
  "waiting before opening news.ycombinator.com…", as a chat already does.
- **A workflow's downloads go into its folder** (#352). A file the agent's
  browser downloads during a workflow run is also saved to `downloads/` in
  the workflow's folder, listed with the run's results, and never replaces a
  file already there (a second copy becomes `name (2)`).
- **Open a link in the agent's browser** (#353). Right-clicking a link in a
  chat reply or a source list offers Open in your browser, Open in the
  agent's browser and Copy link. The second opens the page with the agent's
  own browser profile, so you can sign in or pass a check there before the
  agent needs it. It needs Settings → Computer on.
- **What's new after an update** (#354). The first launch after an update
  says "Conduit was updated to …" once, with a What's new button that opens
  that release's notes on the site. Settings → Updates and Settings → About
  link to the notes too, and the GitHub release page now carries the notes
  themselves.

## [1.0.0-rc.34] - 2026-11-17

The agent's browser now browses at a human pace, so sites are less likely to
turn it away.

### Changed

- **Human pace by default** (#346). The agent's browser now pauses to read
  each page, opens at most six pages a minute on one site, and backs off when
  a site asks it to slow down. This applies to everyone, including people who
  used the browser before this release. Fast pace is still available in
  Settings → Computer. Time spent waiting doesn't count against a turn's time
  limit.

### Added

- **Pace per chat and per workflow** (#347). A chat's browser menu has a Pace
  choice (As in Settings, Human or Fast), and a workflow's Start panel has
  Browsing pace. Workflows that run while nobody is watching use Human pace
  unless the workflow picks its own. When a page load waits 2 seconds or
  more, the chat says so, for example "waiting before opening
  news.ycombinator.com…", even when that step is folded into the turn's
  summary line.

### Fixed

- **A slide, draft or spreadsheet call with bad arguments no longer stalls a
  turn** (#348). When the model left out a required field (a slide without its
  layout, say), the call stayed "running" and the model was told only "Tool
  call did not complete", so it repeated the same call until the turn ran out
  of steps. Now the call fails with the reason, for example "missing field
  `layout`", and the model fixes it on the next try.

## [1.0.0-rc.33] - 2026-11-15

The agent's browser can sign in with a password you saved, without the model
ever seeing it.

### Added

- **Saved sign-ins** (#344). Settings → Computer → Saved sign-ins keeps a
  site, a username and a password. The password goes to your system's
  keychain; the list shows only sites and usernames. When the agent needs to
  sign in to that site, a card asks you first, then the app fills in the
  form itself, on one page or a username page followed by a password page.
  The model never gets the password: it can't type it, and wherever a page
  shows it, the model reads "(saved password hidden)". If the saved sign-in
  doesn't get through, you're asked to finish. Workflows that run while
  nobody is watching can use a sign-in only if you turn on its switch, which
  is off by default.

## [1.0.0-rc.32] - 2026-11-15

The agent's browser can download files you allow, and can look at the page.

### Added

- **Downloads ask first** (#342). When a click by the agent starts a download,
  a card shows the file's name and size and asks: Do it, Always on this site,
  or Don't. Programs and scripts are always refused, and so are files over
  100 MB and more than five downloads in one run. A file you allow never goes
  to your Downloads folder: it is saved with the conversation, the model reads
  it, and a card under the step offers Save as…. "Always on this site" adds
  the site to the chat's site list, which also lets the agent act there
  without asking.
- **The agent can look at the page** (#340). Models that accept images get a
  `look_at_page` tool: a picture of the page in the agent's browser, for when
  the page's text isn't enough. The picture is saved with the conversation
  and sent to the model provider you chose.

### Fixed

- `look_at_page` is offered only to models that OpenRouter's own model list
  says accept images, and that list is fetched before the first browser turn
  if it hasn't loaded yet (#341).

## [1.0.0-rc.31] - 2026-11-14

The agent's browser no longer saves downloads or shows site permission prompts.

### Fixed

- **Downloads started by the agent are refused** (#338). Before, a link or
  button that downloaded a file could save it into your own Downloads folder
  without asking, and the agent wasn't told. Now the agent's browser refuses
  every download and the agent sees "This started a download (*name*).
  Downloads aren't available, so nothing was saved." Asking before a download
  comes in a later release.
- **Site permission prompts are refused** in the agent's browser:
  notifications, location, camera, microphone, clipboard reading and MIDI.
  Nothing waits on a prompt in a window nobody is watching.
- The Writing studio's side panel no longer jumps back to "Ask" right after
  you open another tab (#337).

## [1.0.0-rc.30] - 2026-11-13

Clearer browser approvals in chat.

### Fixed

- **Browser approvals in chat read properly** (#333). The card now says
  "first action on this site in this chat" instead of "in this workflow",
  uses the normal interface font, and no longer sits under a "Tool call
  complete" line while it waits for you.
- Browser steps show plain names ("Opened page", "Clicked") with what each
  action was for, instead of raw tool names like `open_page` or `click e4`.
- Element types on approval cards ("link", "button", "text box"…) are
  translated in every language, in chats and workflows.
- Addresses in "pages visited so far" show readable characters instead of
  percent-encoding.

## [1.0.0-rc.29] - 2026-11-12

Browser use: agents read, click and type in a real browser, in workflows and in chat.

### Added

- **Agents read web pages in a real browser** (#329). Workflow agents and
  helpers with "Use the browser" open pages in your installed Edge, Chrome,
  Brave or Chromium, with its own separate profile, so pages that build
  themselves with JavaScript can be read. Local and private-network addresses
  are refused. Pick the browser, or reset its profile, in Settings →
  Computer. If a site shows a human check, you're asked to finish it in the
  browser window; Conduit never solves checks itself.
- **Agents click, type and choose on websites** (#330). Workflows can let
  their agents act on pages. They ask before anything that spends money,
  changes an account or signs in, and the first time on each new site.
  "Always on this site" and "Allow on all sites" remember your answer for the
  workflow. Typing passwords and your saved API keys is refused. When a site
  needs you signed in, you sign in yourself in the browser window; the agent
  never sees what you type.
- **Browse from a chat** (#331). A **Browser** button beside Web and Research
  lets the assistant use the browser in that chat, one message at a time, in
  the same tab. Approvals and questions appear right in the chat, and come
  back if the window reloads.

### Fixed

- Links in replies, sources and search results now open in your browser;
  before, clicking them did nothing.
- Links with brackets in them (Wikipedia titles) are no longer cut short.

## [1.0.0-rc.28] - 2026-11-11

Dictation: talk to the composer instead of typing.

### Added

- **Dictation** (#327). A microphone beside Send records you; click it again
  (or wait for the five-minute limit) and the text lands in the composer.
  Escape discards the recording. Your voice goes to the transcription
  provider you choose in the new **Settings → Voice**: OpenAI, OpenRouter or
  Groq, with your own key. Automatic picks one you already have a key for.
  Dictation is off in local-only mode.
- When dictation isn't set up yet, the microphone shows a dashed outline and
  opens Settings → Voice. Setup also mentions dictation, and a setting hides
  the button if you don't want it.

PowerPoint in and out, and replies read aloud.

### Added

- **Save a deck as PowerPoint** (#325). Slides' Export menu has a new option,
  "PowerPoint — slides you can edit", on every platform. The file matches the
  deck as the app draws it: the same fonts, sizes, colours, cards, lines and
  backgrounds, in the same places. Text stays editable, charts are native
  PowerPoint charts ("Edit Data" opens their numbers), and speaker notes come
  along.
- **Read PowerPoint files** (#324). Attach a .pptx to a message, or add one to
  Documents, and the model reads its slides in order, with tables, chart
  data and speaker notes. Macro-enabled .pptm files are still refused.
- **Read aloud** (#323). A speaker button under each reply reads it out with
  your system's voices, in the reply's language. Click it again to stop.

### Changed

- Model prices refreshed from models.dev.

## [1.0.0-rc.26] - 2026-11-06

Charts in spreadsheets, Word export for documents, and approvals that say what
they'll do.

### Added

- **Charts in spreadsheets** (#321). Ask for a bar, line or pie chart and it
  appears under the sheet, in the app's colours for both themes. Charts follow
  the data when rows are added or removed, and the downloaded .xlsx has real
  Excel charts.
- **Save as Word** (#319). Writing documents export as a Word file (.docx)
  next to Markdown and HTML, with real headings, lists, tables, links and code
  blocks.
- **Approvals say what will happen** (#318). Each approval now opens with one
  plain sentence, such as "Run “npm test” in ferry" or "Write report.md
  (2.1 KB) in Documents". The tool, arguments and folder are still shown below.
- **Rename a spreadsheet** (#320). The assistant can now change a
  spreadsheet's title, for example after removing a product from "6 Products".

### Changed

- Model prices refreshed from models.dev.

## [1.0.0-rc.25] - 2026-11-06

The window no longer opens black on older macOS versions.

### Fixed

- **The window stayed black on macOS Monterey** (#310). macOS runs Conduit's
  interface in the system WebKit, and the interface had been built for
  Safari 16.4 and newer. Older WebKit couldn't read the main script, so
  nothing drew. It is now built for Safari 14, which covers macOS 11 and up.
  Thanks to the reporter, whose startup check report pointed straight at it.

### Changed

- Model prices refreshed from models.dev.

## [1.0.0-rc.24] - 2026-11-06

Ollama tool calls work again, and Conduit reports a window that opens blank.

### Fixed

- **Ollama failed after any tool call** with "Value looks like object, but
  can't find closing '}' symbol" (#308). Conduit sent the arguments of earlier
  tool calls to Ollama as text, but Ollama needs an object, so the next request
  was rejected even though the tool had already run. Tool calls now go through.

### Changed

- Once per launch, Conduit checks that its interface actually appeared. If the
  window stays blank, it writes `boot-check.txt` to the app's log folder and
  shows a dialog saying where to report it. This is to track down the black
  window on macOS Monterey (#310).
- Calls from the interface to the app's backend no longer bounce off the
  content security policy and fall back to a slower route, and one math font
  is now shipped as a file instead of inline.
- macOS and Linux no longer log a refused notification permission check on
  every launch. It had no visible effect.
- Model prices refreshed from models.dev.

## [1.0.0-rc.23] - 2026-11-05

Opening a chat brings back its latest artifact.

### Fixed

- **Opening a previous chat shows its artifact again.** The panel used to show
  the chat's artifact list until you clicked one. It now opens the artifact you
  last had open, or the most recently changed one. A chat you left on the list
  still opens on the list.

### Changed

- Every macOS build is now launched before a release is published, so a build
  that crashes at startup can't ship.
- The README lists Spreadsheets as a feature.
- Model prices refreshed from models.dev.

## [1.0.0-rc.22] - 2026-11-03

Conduit starts on macOS again, and spreadsheets get the currency, new rows and
totals right.

### Fixed

- **Conduit crashed on launch on every Mac** with "a webview with label `main`
  already exists" (#301). The macOS window settings left out a flag, so the
  main window was created twice. The window also opens at its proper size
  again.
- **Spreadsheets use the currency you asked for.** Euro, yen or yuan sheets no
  longer show `$`, on new rows or anywhere else, and formats such as `R$` or
  `CHF` no longer turn cells into `#VALUE!`.
- **An inserted row fits in.** It takes the formats and formulas of the row
  above, and a total that ends just above it grows to include it
  (`SUM(B2:B7)` becomes `SUM(B2:B8)`).
- Writing a value into a formatted cell keeps its format, and numbers a model
  sends as text are stored as numbers.
- Fewer failed spreadsheet edits from small differences in how a model words
  the change.
- A request for a "Tabelle" or a budget mentioning a version number ("Ferry
  1.0") builds a spreadsheet instead of a web page.

### Changed

- The spreadsheet panel shows numbers the way your app language writes them
  (for example `6.000,00 €` in German).
- Model prices refreshed from models.dev.

## [1.0.0-rc.21] - 2026-11-02

Spreadsheets in chat, Excel files you can attach, a clear sign when a model has
finished editing, and an update prompt you can't miss.

### Added

- **Spreadsheets.** Ask for a budget, a price list or a loan calculator and the
  chat builds a real spreadsheet: formulas that recalculate, number, currency,
  percent and date formats, several sheets, frozen headers. It opens beside the
  chat, and you change it by asking ("add a row for March", "make column C
  euros"). Export it as an .xlsx file that opens in Excel, Numbers or Google
  Sheets.
- **Excel attachments.** Attach an .xlsx file to a chat, or add one to
  Documents, and the model reads its sheets as tables.
- **You can see when a model has finished editing.** Under the reply, a line
  says "✓ Done · Updated “Menu” · 3 changes" (or "Still working on…" while it
  runs); click the title to open the document. The document panel shows
  "Editing…" and then "✓ Done". A chat that finishes while you are in another
  one shows "Done" in the sidebar until you open it, and if Conduit is in the
  background when a long reply finishes you get a system notification
  (Settings → Agent to turn it off).
- **An update prompt that stays.** With update checks on, a new version now
  shows a message that stays until you close it, with **Install and restart**.
  With automatic updates, a downloaded update offers **Restart now**. Conduit
  checks each time it starts, and an install you start during a reply waits
  for the reply to finish.

### Fixed

- **A model editing a document in several passes now finishes.** The turn
  ended after the first edit, so "three changes, one at a time" stopped after
  one. Only a turn that creates a document can now end straight after writing
  it.
- Document titles a model wrote HTML-escaped ("Maple &amp;amp; Rye") now read
  "Maple & Rye".
- The document panel no longer shows "(inline payload)" for a stored document.

### Changed

- "Finish after a document write" in Settings → Agent is now "Finish after
  creating a document": edits always get a closing round.
- Model prices refreshed from models.dev.
- `pulldown-cmark` 0.13.6 (RUSTSEC-2026-0433) and `async-executor` 1.14.1
  (1.14.0 was yanked).

## [1.0.0-rc.20] - 2026-11-01

Six new providers, fewer wrongly blocked tool results, and a connector you
name is used straight away.

### Added

- **Six new providers: Cerebras, SambaNova, DeepInfra, Novita AI, MiniMax and
  NVIDIA NIM.** Add a key in Settings → Providers and their models appear in
  the model picker, each with a base URL field. SambaNova, DeepInfra and Novita
  AI list their prices, so their models show what they cost. Conduit now
  supports twenty-three providers.

### Fixed

- **Tool results are no longer blocked over ordinary prose.** A web page or
  document that merely contained a phrase like "act as a ..." or "you are
  now ..." in the middle of a sentence was stopped as a prompt-injection
  attempt. Now only text that opens a sentence with an instruction counts, and
  your own answers to an agent's question are never blocked.
- Fields in the agent editor, project settings, workflow editor, branding, the
  agent's question box and app details read their value as you type, so a fast
  edit can't come out blank.
- No more "no artifact content" notice after a turn that started a slide deck.
- **A connector you name is offered directly.** When your message names a
  connector (an MCP server), its tools are available straight away instead of
  being hidden behind tool search.

### Changed

- Model prices refreshed from models.dev.
- Dependency updates: the tauri group (including the dialog plugin), `rand`,
  React, Vite and Vitest, and the JavaScript and Rust minor and patch groups.

## [1.0.0-rc.19] - 2026-10-31

Compare models: Retry keeps every answer, any model can answer again, and the
answers sit side by side.

### Added

- **Retry keeps the earlier reply.** Retrying the last reply no longer throws
  the old one away. Each retry is kept as a version, and a `‹ 2 / 3 ›`
  switcher under the reply moves between them; the chat continues from the one
  showing. An earlier reply shows its versions but cannot switch, because the
  messages after it were written from the one it has.
- **Retry with another model.** The arrow next to Retry opens the model menu.
  The model you pick answers the last question again, for that reply only: the
  chat keeps its own model. The command palette has **Retry with another
  model…** too.
- **Compare.** **Compare** next to the switcher opens the versions side by side
  in the panel on the right, each with the model that wrote it, its answer and
  its cost. **Use this one** picks a version for the last reply, and **Fork
  from this version** starts a new chat that continues from any version.
- A reply now records the model that wrote it, so its model line still names
  the right model after the chat is reopened.

### Changed

- Model prices refreshed from models.dev.

### Note

- This release adds a database migration. If you go back to rc.18 afterwards,
  it says your data was opened by a newer version and leaves it alone; install
  rc.19 or later again to open it. rc.17 or earlier sets the database aside as
  `conduit.sqlite.corrupt-<time>.bak` in your data folder and starts empty;
  your data is still in that file.

## [1.0.0-rc.18] - 2026-10-30

Projects: give every chat in a folder the same instructions, documents,
skills and working folder.

### Added

- **Projects.** The rail's Folders are now Projects. Any project can have
  settings that every chat in it uses: **instructions**, **Documents
  collections** searched in each chat, **skills** turned on in each chat, and a
  **working folder**. Open them from the project's ⋯ menu → **Project
  settings**. A project with no settings is just a folder, as before.
- Instructions stack: your Settings instructions, then the project's, then the
  chat's own, each labelled for the model. A chat's own collections and skills
  are added to the project's. Settings are read when a message is sent, so
  editing a project, or moving a chat in or out of one, applies to its next
  message.
- **New chat here** in a project's ⋯ menu starts a chat inside it, in the
  project's working folder, so the model can read and write files there and
  the folder's `AGENTS.md` goes with every message. Chats already in the
  project keep their own folder, and any chat can still change it.
- In a chat, a project chip in the composer opens the project's settings, and
  the chat settings popover lists what the chat also uses from Settings and
  the project. A project's ⋯ menu also has Rename and Delete; deleting asks
  first and keeps the chats.

### Fixed

- **Going back to an older version no longer empties your chats.** A version
  that finds your data was last opened by a newer one now says so and leaves
  the data alone, instead of setting the database aside and starting empty.
  This protects going back to this release or later; see the note below for
  rc.17 and earlier.
- The composer's popovers (chat settings, skills, documents, connector prompts
  and resources) open downward when there is no room above, so in a new, empty
  chat their top is no longer cut off.

### Changed

- Model prices refreshed from models.dev.

### Note

- This release adds a database migration. If you go back to rc.17 or earlier
  afterwards, that version cannot open your data: it sets the database aside
  as `conduit.sqlite.corrupt-<time>.bak` in your data folder and starts empty.
  Your data is still in that file; reinstall rc.18 or later and put it back.

## [1.0.0-rc.17] - 2026-10-28

Continue a reply that hit the output limit, skills made from a chat or
imported from GitHub, a quick-ask shortcut, and connector tools that stay out
of the way until a model needs them.

### Added

- **Continue a cut-off reply.** When a reply stops at the output limit, the
  note under it has a **Continue** button. The model picks up exactly where it
  stopped, in the same message, with no new message from you. It works with
  every provider.
- **Make a skill from a chat.** The command palette's "Make a skill from this
  chat" has the current model draft a skill's name, description and
  instructions from what you asked. You edit the draft; nothing is saved until
  you choose Save, which also turns the skill on for that chat. Tool output and
  document text are never sent to the draft.
- **Import a skill from GitHub.** Settings → Skills takes a
  `github.com/owner/repo` link or a link to a folder in it. Only that folder is
  unpacked, and scripts in a skill are never run. A name that already exists
  now offers to replace the skill instead of failing.
- **Quick ask shortcut.** Off by default. Set one in Settings → Chat and it
  opens a small ask box from anywhere; Enter sends the question to the app,
  which opens it like the Home ask box. Esc or clicking away hides the box. Not
  available on Linux Wayland, where global shortcuts generally don't work.
- **Tool search for many connectors.** When a chat would offer more than 20
  connector tools, or their descriptions run long, the model gets a
  `search_tools` tool instead of the whole list and loads the tools it finds
  for that turn. With fewer tools nothing changes, and approvals work as
  before.

### Fixed

- **Windows:** a connector started from a command, such as `node` or `npx`,
  no longer opens a console window that reappears when you close it.
- **Releases:** a new release stays a draft until every installer is
  attached, so the website's download links no longer fail while a release is
  being published.

### Changed

- Requests to OpenRouter use its current attribution header names and list
  Conduit under general chat and personal agents.
- Model prices refreshed from models.dev.

### Security

- Raised pulldown-cmark to 0.13.5 (exponential event growth with
  `ENABLE_WIKILINKS`, which Conduit does not turn on).

## [1.0.0-rc.16] - 2026-10-26

HTML files in chat and Documents, a tidier Settings, and a security update.

### Added

- **HTML files** can be attached to a chat and added to Documents, alongside
  PDF, Word, text, Markdown and CSV. The page's title and text are read;
  scripts, styles and other code are left out.

### Changed

- **Settings:** Usage & cost and Updates have their own sections. About shows
  the version, links to the website, source code and issue tracker, the
  license, and where the app keeps its files on this machine. The command
  palette opens the new sections directly.

### Security

- Raised undici, used only by the test suite, to 7.30.1
  (GHSA-xjj6-f33q-929c, GHSA-4qv8-2p9j-2685, GHSA-f72v-6w45-q472). The app
  itself does not ship undici.

## [1.0.0-rc.15] - 2026-10-26

Fixes found by running agents on a real shopping task, a crash on long tool
results, and a way to let a connector tool that says nothing about itself run
without asking.

### Added

- **Mark a connector tool "Only reads".** In Context → Connectors, each tool
  of a running connector now shows what it declares: only reads, changes
  things, or always asks. A tool that declares nothing asks before every call;
  tick **Only reads** for one you trust to only look things up, and it runs
  without asking in chats, agents and workflows. A tool that says it changes
  things, or is sensitive, keeps asking.

### Changed

- **An approval card for a tool that declares nothing** now says the tool
  doesn't say whether it changes anything, instead of "may change an external
  system", and points to **Only reads**. Workflow and agent editors label
  such tools the same way.
- **A workflow step waiting for you** shows under **Needs you** on the Agents
  page and reads "Waiting for you" in the run view. It no longer counts as a
  running agent on the Agents badge or the **Working** filter.
- **A chat asked to one of your agents** shows that agent and its model in
  the status line.
- **The agent editor's default model** reads "Default model".
- **An agent used by a routine** says so on its card, instead of "Not used in
  a workflow yet".
- **An agent that remembers** is told to save what its next run needs when a
  task compares with earlier runs ("since your last check").
- **Reading web pages:** compressed pages (gzip, Brotli, deflate) are read,
  and a page that blocks automated readers says so instead of returning
  unreadable text.

### Fixed

- The model picker in a new chat had no search field: the top of the menu was
  cut off.
- A tool result over 50,000 bytes with non-English text could crash the reply.
- A reply that stopped on an internal error left its helpers "Working"
  forever; it now ends them and says the reply stopped.
- Ordinary review pages were blocked as prompt injection when they contained
  text like "Assistant:" mid-line.
- A redirect sent to a helper showed after its answer, and was gone after a
  restart. It now shows where it was sent and is kept.
- Text typed for a helper went to the main chat if the helper finished first.
  It is kept, with a note that the helper finished.
- Clicking a workflow step under **Running now** did nothing; it opens the
  run.
- **Stop** scrolled out of sight in a long agent view; the header stays on
  top.
- A toast announced a helper finishing while you were already watching it.
- The Workflows list kept saying "Waiting for you" after you answered.
- Saving one agent setting could reset the other agent settings.
- "Save it as a document" in a chat was not recognised as asking for a
  document.

## [1.0.0-rc.14] - 2026-10-24

Agents become something you define once and use everywhere: in chat, in
workflows and on a schedule. They can work side by side, remember what they
learn and read your documents, and you can open any of them to watch, stop or
redirect it.

### Added

- **Your agents.** On the Agents page you make an agent once (name,
  instructions, model, tools, the agents it may hand work to, and a token
  limit) and use it in any workflow. A workflow keeps a reference, so editing
  the agent changes it everywhere. Four starters come with a new profile:
  Researcher, Writer, Reviewer and Data analyst. Deleting an agent gives each
  workflow that used it its own copy.
- **Agents in chat.** Type `@` in the message box to pick one of your agents
  for that turn, or press **Ask** on its card. In Settings → Agent you choose
  which agents the assistant may hand work to; each hand-off runs on that
  agent's own model and shows as one line in the reply, with its status,
  tokens, cost and time.
- **Helpers work side by side.** Several hand-offs in one go run at the same
  time (up to 3 by default, 1–4 in Settings → Agent). Helpers that change
  things, such as using your computer or a connector action, still work one
  at a time. Under a reply, **Helpers** totals tokens and cost by model.
- **Open an agent to watch it.** Clicking a hand-off shows that agent's live
  view: its task, tool calls, tokens and cost. **Stop** ends that helper only,
  and **Redirect** (or the message box) sends it a new instruction while it
  works. Back or Esc returns to the chat. A toast says when a helper finishes
  or needs approval, the Agents rail button counts running agents, and the
  Agents page lists what is running now.
- **Routines.** **Run on a schedule…** on an agent's card gives it a task to
  do daily, on weekdays, every few hours, or when a feed or folder has
  something new. Each answer lands in Results, with an optional notification.
  A reply from one of your agents offers **Schedule this…**, and **Turn into a
  workflow** makes a routine an ordinary workflow you can edit.
- **Agents remember and read.** An agent set to **Remembers** keeps its own
  notes between runs, which you can see and edit in its editor. **Reads** lets
  it search the knowledge collections you pick.
- **Have it reviewed.** The document panel's ⋯ menu can send an HTML,
  Markdown or text document in a chat to your Reviewer agent. If it finds
  problems, the chat revises the same document; otherwise a toast says it
  looks fine.
- **App notes open.** A note the app sent for you, such as a review's
  findings, opens to show exactly what was sent.

### Changed

- **Workflow helpers** can come from your agents (**Add from your agents**),
  be copied into one workflow (**Make a copy here**), or be saved to your
  agents (**Save to your agents**). A workflow's agent step can also run as
  one of your agents, with its instructions, model, tools and token limit.
- **The workflow side panel can be dragged wider or narrower**, and keeps its
  width.
- **A workflow run shows its agents as a tree** under each step, with totals
  by model and the same Stop and Redirect controls.
- **A chat turn stops after 15 minutes.** A helper's waiting time doesn't
  count against the assistant's clock.
- A profile opened with this version can't be opened by an older build.

### Fixed

- A helper's tokens were counted twice.
- A helper that reached its token limit lost its work. It is now warned at
  75% to answer with what it has, and a finished answer is kept.
- Two helpers in one workflow step that both needed approval no longer
  overwrite each other's request; they ask one after the other.
- Stopping one helper no longer cancels other turns' approvals or questions.
- A workflow step running as one of your agents now keeps to that agent's
  token limit.

### Security

- **Updated rustls-webpki and webpki-roots**: the distrusted emSign
  intermediates are no longer accepted.
- **Updated tokio to 1.54.1**, vite to 8.3.5, katex (through mermaid) to 0.18
  and dompurify to 3.4.17 for their advisories.

## [1.0.0-rc.13] - 2026-10-20

Conduit now fits small windows, phones and tablets, reads in your language in
more places, and fixes a run of chat, app and computer-use problems found in
live testing.

### Added

- **Phone and tablet layout.** Below 720px wide the rail becomes a bottom tab
  bar (Home, Chats, Apps, Inbox, More), with the other areas and the theme
  switch in a More sheet. The chat list and the document panel open full
  width, two-column pages (Workflows, Settings, Context, the Slides and
  Writing studios) stack, and on touch screens hover-only actions stay
  visible with larger tap targets. The window can now be as narrow as 360px.
- **The rail works in short windows.** Below 820px of height the rail turns
  compact, and its destinations scroll instead of squeezing together, with
  Settings kept at the bottom. The light/dark switch moves to the title bar.
- **Stop a reply that is still running after a reload.** If the window
  reloads while a reply is still working, or waiting on one of its questions,
  the chat finds it again: Stop comes back, and so does the question's form.
- **Run one command outside the folder when a confined build fails.** On
  Windows, a build tool such as `cargo` can fail inside the folder limits.
  When you are watching the run, a second card offers to run exactly that
  command once outside the folder. Nothing is remembered, and unattended
  runs only tell the agent why it failed.

### Changed

- **Research reports in your language.** The plan, findings and report follow
  the language of the question, and the report's own headings and notes
  (Summary, Findings, Sources and the rest) come in all eight languages.
- **More of the app in your language:** the agent's progress line
  ("Writing the next section…"), the reason a computer-use card asks, the
  buttons on an unopened document card, and starter apps' names after you
  switch languages.
- **Rail labels shrink to fit** instead of breaking inside a word in German,
  Spanish, French and Portuguese.
- **Resizing the window no longer lags**: animations pause while you drag.
- **The Agents page's working status** stays a tidy box of up to three lines;
  the full task is in its tooltip.

### Fixed

- Replies no longer start with "[App record of the tools you called…]".
  That record is kept out of the model's view of earlier replies, and old
  copies of it are removed from history.
- A question a reply is waiting on comes back when you leave the chat and
  return, instead of disappearing and blocking the next message.
- After a restart, tool rows and "Thought for…" show their real durations,
  not "1ms" and "1s".
- Writing: when a model answers the "write the draft" step without writing
  anything, the app asks once more for the first section instead of
  stopping with an empty draft.
- A page from the chat you just left no longer opens in the next chat's
  panel, so **Save as app** can't save the wrong page.
- Save as app: sites listed with commas are split into separate hosts, and
  long lists wrap instead of pushing Save off screen.
- A page that fails to load a script now names the script (and its bad
  integrity hash, if any), so **Ask to fix** can fix the real cause.
- The artifact panel opens wide enough to use on a narrow window, and a new
  chat beside it keeps its message box reachable.
- An app you just opened no longer reads "Not opened yet", and an open app's
  ⋮ menu opens under its button instead of the window's corner.

## [1.0.0-rc.12] - 2026-10-15

Workflows become something you can see and build on a canvas, and their agents
can now act for you, with your approval, on connectors and on your computer.
The app also gets a grouped navigation rail, example content for new profiles
and a pass on readability.

### Added

- **Workflows on a canvas.** "How it's built" has a Canvas / List switch. The
  canvas draws the start, each step, loops and the lines between them, and
  each step shows its live status during a run: running, finished, failed,
  skipped or waiting for you. Loops count their items ("8 of 8"). Selecting a
  step shows its inputs and outputs.
- **Edit a workflow on the canvas.** Add steps from a palette, drag them to
  reorder or into a loop, and drag a wire from one step to another to pick
  which output goes into which field. Steps with problems are marked, and
  leaving with unsaved changes asks first.
- **Branches, parallel steps and joins.** The new "If… otherwise" step sends
  the run down a Yes or No path, and the path not taken is shown as "Not
  taken". A step can wait for any earlier steps, and steps that don't depend
  on each other run side by side (up to 4 at once). A "Runs after" control on
  each step does the same without dragging. Existing workflows run as before.
- **Results you can find.** Every finished run keeps what it saved, with a
  preview. The workflow page opens on its latest result, a Results tab lists
  them per workflow, and a Results toggle in the Workflows sidebar lists
  everything, with unread dots and "Mark all as read". Home shows "Fresh from
  your workflows", and a scheduled run's notification offers **Open**.
- **Agents that act, with your approval.** When a workflow step wants to use a
  connector tool that sends, posts or edits something, the run pauses and
  shows the exact call. Choose **Send**, **Edit** and send, or **Don't send**,
  or allow that action from now on in this workflow. "Outside actions" in the
  Start panel turns asking on or off per workflow and lists what is allowed.
  Agent steps can use up to 10 connector tools.
- **Inbox.** Everything waiting for you across workflows is in one place.
  The rail's Inbox shows a dot, and new requests raise a system notification.
- **Agents that hand work to helpers.** A workflow can define helpers, each
  with its own instructions, model, tools and token limit. An agent step
  hands tasks to them and gets their answers back.
- **An Agents page.** One card per agent step and helper, showing whether it
  is working, its model, tools, computer use, hand-offs, and tasks, failures
  and tokens over the last 30 days. Search, and filter by All, Working or
  Helpers.
- **Agents that use your computer.** Off by default, turned on in Settings →
  Computer. A workflow's agent step or helper can opt in with "Use the
  computer" and a folder you choose. It can then run commands, list, read and
  search files, and write or edit files in that folder.
  - Every command asks for approval unless one of the workflow's allow rules
    covers it. Some commands always ask, such as deleting files, `git reset
    --hard`, force pushes, system tools, shells and long or unusual commands.
  - After the agent reads outside content, such as a web page or a connector
    result, allow rules stop applying for the rest of that run.
  - File changes show a diff and ask first, unless you let the workflow change
    files freely in its folder.
  - On Windows, commands run confined to the folder.
  - Run details list every command and file change, who approved it, the exit
    code and the output.
- **Approval cards that explain themselves.** A command shows one line with
  the agent's purpose and why it is asking. Risky commands get their own card
  with **Don't run** as the main button and **Run anyway** beside it. "Run and
  allow …" shows the rule it would add, and "So far in this run" lists what
  the step already did.
- **A Permissions tab on each workflow.** It shows the workflow's command
  rules and how often each was used, the built-in list of commands that always
  ask, and rules suggested from commands you approved in the last 10 runs.
- **Connector triggers.** A workflow can start when a connector's read-only
  list tool returns something new, checked every 15 to 1440 minutes. Each new
  item starts a run, and its fields can be used in the steps.
- **AI drafting covers more.** Drafts can now use branches, parallel steps,
  your installed connectors and their tools, helpers and the computer. Anything
  it invents, such as a connector you don't have, is removed and noted.
- **A grouped navigation rail.** Home; Chats, Slides, Writing; Apps, Manage;
  Workflows, Inbox, Agents; Context; Settings. The current place shows a solid
  icon. Ctrl+1 to Ctrl+9 follow the rail.
- **An Apps home screen.** Your apps as cards with name, category, last
  opened, what the app does and whether it uses the internet or your model,
  with search and a **New app** button. **Manage** keeps the previous Apps
  page.
- **Context.** Documents, Library, Connectors and Memory are tabs in one place
  and reopen on the last tab you used.
- **First-run examples.** A new profile starts with a World weather app, the
  chat that built it, a chat with a plan for a rainy Saturday, an 8-slide
  "How LLMs work" deck and a Morning briefing with a result waiting, in your
  language and with no API key needed. They are marked "Example", and
  Settings → Privacy & data → Remove all examples deletes them.

### Changed

- **A better Morning briefing starter.** It reads 8 stories matching a
  "What I care about" input, follows each link, and saves a new dated briefing
  each run, grouped by theme with a link, the site, a summary and "Why it
  matters" for each story. It has a **Language** input.
- **Workflows page rebuilt around the canvas.** An open workflow has a header
  with Edit, a ··· menu and Run now, summary chips, and Steps, Runs and Results
  tabs. While editing, a bar keeps the problems count, Edit as JSON, Cancel and
  Save in view, and **+ Add a step** offers steps in four groups.
- **Runs survive a restart.** A run waiting on Ask me, a review or an outside
  action carries on after Conduit is closed and reopened, keeps its original
  deadline, and doesn't repeat finished steps or send an action twice. Time
  spent waiting for you no longer counts against a run's time limit.
- **"Use this" on a starter you already have** offers **Open it** or **Make
  another copy**.
- **Readable type.** No text in the app is below 12px. Dark has brighter
  secondary text and clearer cards. Light has a cooler background, white
  cards, stronger lines and text, and an ink-blue rail. Labels are in sentence
  case, status chips are clearer and disabled primary buttons are grey.
- **One accent colour.** Slides, Writing, Apps and Workflows keep their own
  colours on Home only.
- **Page header bands with icons.** Each page title sits in a bordered band and
  leads with its rail icon, and the rail runs up to the top of the window.
- **Requests to OpenRouter are credited to conduitllm.com** instead of
  conduit.app. Usage from older versions stays credited to conduit.app.
- A profile opened with this version can't be opened by an older build.

### Fixed

- **The workflow canvas no longer stays on "Running…"** after a run has ended.
- **The slide strip uses the app's thin scrollbar.**
- **Links in a workflow's document work.** They ask first, then open in your
  browser.
- **Markdown shows links and code inside bold and italic text** instead of raw
  characters.
- **A branch answering "no" no longer makes the run read as "Nothing new"**,
  and a stopped run is no longer titled "Failed".
- **Choosing Don't send on an outside action stops the run** with a reason
  instead of failing it.
- **The Start node shows an outline when selected**, like other steps.
- **Onboarding turns local-only mode off** when you pick a cloud provider, so
  chat and the weather app work straight away.
- **The "Summarize a page" starter cites the page it read.**

### Security

- **Updated rustls to 0.23.46**, which addresses four advisories: debug output
  that could expose TLS session secrets, data leaking when a server rejects
  ECH, a large memory allocation before a certificate is verified, and a
  key-exchange downgrade in the server's reply.

## [1.0.0-rc.11] - 2026-10-10

Pages can now reach the web like real websites, chats can read pages you name,
and the composer puts web search and Research one click away.

### Added

- **Full web access for a page, when you allow it.** A page that loads
  scripts, styles, images or video from other sites asks once: "This page
  wants full web access", and lists what it tried to load. Allow it and the
  page loads like a website: libraries from CDNs, map tiles, embedded videos,
  and data from any site without a question per site. It still can't reach the
  app, your files or other pages, link clicks are still confirmed, and model
  calls still ask first. You can take the access back in Settings → Artifact
  security or from the page's site chip. A Settings switch, off by default,
  gives every page full access.
- **Pages with full access get their own address.** Each one runs on its own
  private origin, so sites that check where a request comes from
  (OpenStreetMap tiles, for one) now answer, video embeds play, and a page
  keeps what it saves across reloads and restarts.
- **Clear a page's data, like a browser's "delete cookies and site data".**
  "Clear site data" in a page's ⋯ menu, and "Clear data for all pages" in
  Settings → Privacy & data, which also removes cookies set by embedded sites.
  A page's data is cleared automatically when it is deleted or loses full
  access.
- **Chat can open web pages you name.** With web access on in Settings, any
  chat can read a site or link you mention, such as "open Hacker News and
  summarize the top stories", without turning on web search first. It reads up
  to 12 pages a turn and gets each page's links.
- **Free APIs in Ideas.** A tested list of 29 free, keyless APIs (weather,
  earthquakes, crypto prices, books and more), each with a Try button, plus 22
  new live-data ideas built on them.
- **Web and Research toggles in the composer.** Two labelled buttons next to
  **+** show whether web search and Research are on, and say why when they're
  unavailable.
- **Type `/` for tools.** `/web`, `/research`, `/folder`, `/file` and `/skill`
  from the start of the message box. A new chat also offers starter chips:
  work in a folder, ask about a file, use a skill.
- **Every artifact in a chat, one click away.** When no artifact is open, the
  side panel lists the chat's artifacts, newest first. Opening a chat brings
  back the artifact you last had open in it, and when a chat has several, the
  panel title switches between them.

### Changed

- **Follow-ups reach the open document in any language.** Asking "can you add
  a chart to it?" (or "tu peux ajouter un graphique ?") now edits the document
  that's open, instead of being treated as a question.
- **The model remembers what it did.** Earlier replies keep a short record of
  the documents they made or edited, pages fetched and searches run, so the
  model no longer doubts its own earlier work.
- **The folder a chat can use is always shown.** The default folder from
  Settings now shows as a chip marked "(default)". Removing it turns folder
  access off for that chat only. Picking a folder in a chat no longer changes
  the default.
- **Suggested follow-up chips are gone.** The generic chips above the message
  box ("Tighten the wording" and so on) didn't fit what you were doing, so
  they were removed.
- **"Check now" says when you're up to date.**
- **Updates privacy text corrected.** It said release notes and links were
  sent; they are received. An update check downloads a small file naming the
  newest version, and the request carries only the updater's name and version.

### Fixed

- **macOS and .deb installs can update.** Their update links pointed to files
  that didn't exist, so they never found an update. The release now fails if
  any update link is wrong.
- **Release candidates reach the default update channel**, and the website's
  download buttons always serve the newest release.
- **A page that gave up waiting on a site you hadn't approved yet** now
  restarts when you allow the site, instead of showing "Couldn't reach …" for
  good.
- **The panel no longer stays empty** when a model refers to a page by a
  made-up id.
- **Pages built in stages finish building** instead of stopping after the
  outline.
- The installer no longer includes an internal developer tool.
- Workflows: "How this works" describes current behaviour, and French, Korean,
  German and Japanese wording was fixed.

## [1.0.0-rc.10] - 2026-10-08

Workflows grow up in this release: they can start themselves, use models,
Research, your Documents, your data and your connected apps, and update your
decks and drafts.

### Added

- **Workflows that start themselves.** A workflow can start when a new post
  appears in a feed (RSS or Atom, checked every 15 minutes to once a day) or
  when a new file lands in its folder. Turn it on with "Run automatically":
  the first check only notes what is already there, then each new post or
  file gets its own run, with its title, link or file path ready for the
  steps. A file still being written waits until it's finished; hidden and
  temporary files are ignored. If the feed or folder can't be read three
  times in a row, you get one notification and the workflow says why it's
  paused; it carries on by itself once it can read again. Starters:
  "Summarize new posts" and "Inbox folder".
- **Export a file, or suggest a memory, from a workflow.** An "Export a
  file" step saves Markdown, text, CSV, JSON or HTML into the exports
  folder, with Show in folder on the run. A "Save to memory" step suggests a
  memory for you to accept; it never adds one on its own.
- **Workflows can use your connected apps.** A "Use a connector tool" step
  calls a tool from one of your connectors — list a folder, read a file,
  list a repository's open issues — and later steps can summarize or save
  what comes back. For now only tools that just read can run: anything that
  could change something is shown greyed out and refused when run, without
  asking. The step starts the connector if it isn't running, says plainly
  when it's turned off or needs you to sign in again, and a scheduled run
  asks before using a connector it hasn't used before.
- **Research and Documents search in workflows.** A Research step runs the
  same research as in chat — sub-questions, quotes checked against their
  sources, sources rated — and saves the report, at quick or standard depth
  and on the step's own model; "Weekly research digest" is a starter for it.
  A Documents search step finds the passages in your collections that answer
  a question, with citations, for later steps to use ("Check notes against
  my docs" starter). Scheduled runs ask before researching the web or
  searching your collections, and a Documents search never asks to send your
  documents for embedding on its own — it says so and stops.
- **Describe a workflow and Conduit drafts it.** Say what you want in your
  own words — on the Workflows page, or with the Automate chip on Home — and
  the chat model drafts a workflow, checks it, and fixes what doesn't check
  out. It opens in the editor unsaved, with a short list of what's left for
  you to pick (the folder, the deck); nothing is saved or scheduled until you
  say so. **Save chat as workflow** in the command palette turns what you did
  in a chat into a workflow you can run again; it sees your messages and
  which tools were used, not the pages or documents themselves.
- **A model per workflow, and per step.** A workflow can use its own model
  instead of the one picked in chat, and each summarize or agent step can
  override it: a fast, cheap model for the bulk of the work and a stronger
  one for the final write-up, or a local model for steps that touch private
  data. Workflows with no model chosen keep following the chat model. Each
  step's run shows the model it used. If a chosen provider isn't set up, the
  step uses the chat model and says so; in local-only mode a step set to a
  cloud provider stops with a plain message. A scheduled workflow asks again
  before sending to a provider it hasn't been approved for.
- **Workflows that only speak up when something changed.** A new "Continue
  only if…" step checks a value and ends the run quietly when the check
  fails: has it changed since the last run, is it empty, does it contain or
  equal some text. A scheduled run that finds nothing new sends no
  notification and shows "Nothing new" in the run list; a run that failed
  after seeing a change reports it again next time. Notify and save steps can
  also skip themselves when what they would send or save is the same as last
  time. A new "Watch a page" starter puts it together.
- **Workflows read your data.** A workflow can have its own folder, and a
  "Read a file" step reads text, CSV, JSON, Markdown, PDF or Word files from
  it, never from anywhere else; a scheduled run asks before reading a folder
  it hasn't been approved for. A "Turn text into a table" step reads CSV, TSV
  or JSON into rows and columns that later steps can use or loop over. Web
  addresses that return CSV, JSON or plain text are now kept as they are
  instead of being read like an article.
- **Workflows update your decks and drafts.** "Update a deck" and "Update a
  draft" steps change a saved Slides deck or Writing draft from data or
  instructions: new numbers in a chart, a new "This week" section. Text you
  wrote yourself is never changed, the edit runs in the document's own chat
  (marked as coming from the workflow), and a version is kept before and after
  so "Undo this update" in the run, or History, puts it back. An open deck or
  draft reloads by itself, or offers to when you are typing in it; a deck's
  layout is checked the next time you open it. A workflow and a chat never
  edit the same document at once. Two starters: "Weekly numbers deck" and
  "Monthly report section".

### Changed

- **Workflow step lists read in plain words.** References show as the labels
  you see in the editor ("File path", "fetch · text") instead of raw `{{…}}`,
  and each row in a run leads with what the step did, with its id muted.
  "Show in folder" appears only on export steps.
- **Memories from a workflow say where they came from**: "from the workflow
  <name>".
- **"Test run"** is the label on Run now for a workflow that starts from a
  feed or folder, naming the post or file it will use. The "Inbox folder"
  starter no longer doubles the file extension in the name it exports.

### Fixed

- **A drafted workflow no longer says it can't use its own model.** When you
  ask for a particular model, the draft's notes point you to the Model
  setting instead.
- **Connectors that only offer tools now work.** A connector that has no
  resources or prompts — the official filesystem server, for one — showed
  "0 tools" and couldn't be used; its tools are found now.
- **"npx" works as a local connector's command on Windows.** A bare name
  like `npx` is found the way the command line finds it (`npx.cmd`), instead
  of failing with "program not found".
- **Research reports no longer show internal labels** like "[C51–C53]" when
  the writer cites a range of facts; each becomes a proper numbered
  citation.
- **A dead site no longer breaks a workflow.** A step set to skip on error
  now really lets the run go on: later steps see it as skipped with empty
  text, a page with no title no longer stops a template, and a summary of an
  empty input is skipped without calling the model. When a later step does
  need what a skipped step would have made, the error says which step was
  skipped and why. The Morning briefing starter heads each site with its
  address and shows a site that couldn't be read as one line.
- **Home opens the workflow that needs you.** Answer and Review on Home now
  open Workflows on that workflow with its question or review in view.
- **Workflows remember a run when you come back.** Leaving the page during a
  run and returning keeps Run now off and Stop available, and the run's
  detail keeps updating.
- **An answer that is too long keeps your text.** The answer box stops at
  2,000 characters with a counter, and a refused answer stays on screen with
  the reason.
- **Many pages fit fairly.** When a step reads several pages, each page gets
  a fair share of what the model is sent (150,000 characters in all), with a
  marker where text was cut, and the run shows what the model received.
- **`run.date` and `run.time` are your local date and time**, not UTC.
- **Clearer workflow errors.** A misspelled setting such as `on_error` is
  named with the right spelling instead of being ignored; JSON mistakes give
  a line and column; an unknown step type lists the valid ones; network errors
  drop the operating system's error codes. `\{{` writes a literal `{{`, and
  template syntax errors say so. Skipped steps read "Skipped" in a run.

### Security

- `katex` for math moves from 0.18.9 to 0.18.11 (#163). The 0.16 copy that
  the diagram renderer (Mermaid) brings in is unchanged and still open (low),
  as in 1.0.0-rc.9.

### Notes

- The interface text added for these workflow features in the seven
  non-English languages was machine-translated and has not yet had a
  native-speaker review.

## [1.0.0-rc.9] - 2026-10-07

### Added

- **Slides are built from their parts.** The assistant no longer writes a
  slide's HTML: it picks a layout and fills in its parts (headline, points,
  numbers with their labels, columns, a quote) and the app lays the slide out
  in the theme. Text that is too long for its place is sent back to the
  assistant with what to shorten, before the slide is made. A free-form layout
  remains for slides no layout fits.
- **Charts drawn from the numbers.** Bar, line and funnel charts are drawn by
  the app from the data the assistant gives: axes that start at zero, bars in
  proportion, labels that never collide, sizes readable from across a room.
  Diagrams the assistant draws itself are checked for tiny labels.
- **A layout check after each change.** After the assistant changes slides,
  the app looks at how they render. If text runs off, overlaps, crowds the
  footnote, or a diagram is unreadable, the assistant gets one round to fix
  exactly that; anything left is shown to you as a note. Text you wrote
  yourself is never changed by it.
- **Research rates its sources.** Each page is rated for credibility; a weak
  source is marked in the report's sources and its claims are attributed
  ("an unreviewed preprint claims…") or left out, never presented as
  established fact. Official, public-body and university sites are never
  rated low.
- **Research checks its own report.** A review pass checks every sentence
  against the facts it cites and the rest of the report, and corrects or
  removes what they don't support.

### Changed

- **Research knows today's date**, so "current" means now, and earlier events
  read as past. Figures that differ by year, edition, definition or units are
  explained rather than reported as disagreements; findings are shorter and
  say each point once; the brief's sub-questions don't overlap; an unanswered
  sub-question names the sites whose pages could not be read.
- **Usage & Cost counts every model call.** Research runs, workflow steps and
  chat turns without tools were missing from Usage & Cost and from the daily
  spend alert; they now count.
- The **+** menu says **Attach files…**, since documents attach too.

### Fixed

- **Tool calls run in the order the model wrote them.** With OpenAI-compatible
  providers (OpenAI, OpenRouter, DeepSeek, Groq and others), several tool
  calls in one reply ran in a random order: slides landed out of order and the
  assistant spent many extra steps moving them back.
- **Sent documents show as a file chip**, with their name and type, instead of
  a broken image in your message.
- A slide no longer shows the word "null" where the assistant meant to remove
  a label.
- A slide rejected for being too long keeps its place in the deck when the
  assistant retries it.

### Security

- Patched `lodash-es` (bundled with the diagram renderer), `undici` (test
  tooling only) and `source-map-js` (build tooling only) for the advisories
  Dependabot reported, including four rated high. Still open: `katex` 0.16
  inside the diagram renderer (low; moving it is a major upgrade for Mermaid)
  and `glib` 0.18 (Linux only, pinned by Tauri's GTK stack).

## [1.0.0-rc.8] - 2026-10-06

### Added

- **Attach documents to a message.** Drop a PDF, Word, text, Markdown or CSV
  file on a chat, paste it, or pick it with **+**, and the model reads it.
  Every model gets the document's text, extracted on your machine; models that
  read PDFs themselves (Claude, OpenAI, Gemini, and OpenRouter models that list
  file input) get the PDF, so charts and scanned pages come through too. Each
  attachment says how it will be sent, or why it won't be. In Chats, a drop
  anywhere on the chat attaches; elsewhere a drop still adds to Documents.
- **The assistant can read PDFs and Word files in an attached folder.**
  `workspace_read` used to refuse them as too large or binary; it now reads
  their text, a page of characters at a time.
- **Search in the model picker.** The model menu opens with a search field:
  type to narrow every provider's list, Enter takes the first match. Each
  provider's models are listed alphabetically, and the menu fits between the
  title bar and the composer however tall the list is.
- **Reasoning effort.** Chat settings (and Settings → Chat defaults) have a
  Reasoning effort choice: Auto, Low, Medium or High. Lower effort answers
  faster and costs less on thinking models; Auto leaves the model's default.
  It is sent only to models that accept it, mapped for OpenAI, OpenRouter,
  Anthropic and Gemini.
- **Daily spend alert.** Settings → Usage & Cost can alert you when today's
  estimated spend passes an amount you set. After a chat turn that crosses it,
  a notice shows the estimate and opens Usage & Cost; it appears once a day
  and never stops anything. Off by default. Days follow the usage chart (UTC).

### Changed

- **Claude prompts are cached.** Requests to Anthropic (and Claude models on
  OpenRouter and OpenCode Zen) mark the tools, the system prompt and the
  conversation so far for Anthropic's prompt cache, so a long chat no longer
  pays full input price for its history on every turn. Cache reads and writes
  are priced at their own rates in Usage & Cost.

- **Slides fit their text.** The slide themes shrink what doesn't fit, a step
  at a time down to a readable size, instead of letting it overlap or run off
  the slide: big stat numbers fit their column, long words fit their box, and
  a full slide eases its text and drawings until it fits. Exported HTML and PDF
  match what you see. A new full-width chart layout gives charts the whole
  slide.
- **Deck chats have fewer tools.** The calculator, UUID and random tools are no
  longer offered while editing a deck.

### Fixed

- **Slide headlines no longer get cut off at the top**, and a diagram beside
  the text no longer fills the whole slide height: the image-left layout keeps
  its drawing in its own column at its own shape.
- **Big decks finish building.** Adding slides now counts as progress against
  the turn's time limit, so a long build from a slower model is no longer cut
  off partway; and if a build still ends short, it continues once on its own
  with the slides that are missing.
- **New decks are titled "Untitled deck"** instead of an internal key, which
  the assistant was also shown as the deck's name.
- **DeepSeek models that read images now get them.** DeepSeek V4 Flash and its
  vision variant receive attached images instead of having them dropped;
  text-only DeepSeek models stay text-only.
- **The context gauge knows more models.** It now takes each model's context
  window from the bundled model catalog, so DeepSeek V4 shows its 1M window
  instead of 128K, and other catalog models show their real size too.

## [1.0.0-rc.7] - 2026-10-05

### Added

- **Writing.** A new area on the rail (`Ctrl+5`) for long pieces: blog
  posts, technical docs, reports, newsletters, essays.
  - Describe what you're writing; the assistant proposes an **outline**
    (sections, what each must say, a target length) that you edit and
    approve, then writes the draft section by section into a Markdown
    editor next to the chat. Each section appears in the editor as it is
    being written, and the draft keeps going until every section of the
    outline has text.
  - **Sources.** A draft can look things up on the web (off by default),
    draw on your document collections, or work from a finished
    **Research** report, whose quote-checked facts it prefers. Facts from
    a source are linked in the draft; anything without one is marked
    `[TODO]` instead of being made up. A finished Research card has
    **Write from this report**, and exports end with a Sources list.
  - **What you write stays yours.** Any paragraph you type or change is
    marked as yours, and the assistant keeps it word for word unless you
    ask it to change that text; "Let AI edit" hands it back.
  - Select text for **Rewrite, Shorter, Longer, Clearer, Fix grammar** or
    your own instruction. AI-written text can be shown tinted.
  - **History** keeps a version after every change the assistant makes
    and after your own editing, and restores any of them.
  - Export as Markdown or HTML.
  - Home gets a Writing tile, recent drafts under Pick up, and a **Write**
    chip in the ask box.

### Changed

- **Keyboard:** `Ctrl+5` now opens Writing; Documents, Library, Workflows
  and Connectors move to `Ctrl+6`–`Ctrl+9`. Memory is still on the rail,
  on Home and in the command palette.
- **Costs cover current models.** Prices now come from a snapshot of the
  open [models.dev](https://models.dev) catalog bundled with each release,
  about 790 models across every cloud provider Conduit supports, instead of
  a hand-kept table of 11 older models. Conduit never contacts models.dev
  itself. OpenRouter models use the price OpenRouter lists for them.
- **Your own prices.** Settings → Usage & Cost lets you set or correct the
  price of any model you have used, such as one behind a custom endpoint.
  Your price comes first, and it applies to past usage too.
- **Unpriced is not free.** A model with no known price shows *No price*
  instead of $0, and the total says how many models it leaves out.

### Fixed

- **Costs were 100 times too small.** Usage costs were computed in dollars
  and then displayed as cents. They are now right, and past usage is
  re-priced from its stored token counts, so the history is corrected
  too.
- **Cached prompts were counted twice.** On OpenAI, Gemini, OpenRouter and
  the other OpenAI-style providers, the input count already includes cache
  hits; those tokens were billed at both the input and the cache rate.
- **Approving an outline right after opening a draft could send the wrong
  stage.** A slower load of the draft could land after the approval and put
  it back to the outline stage, so the assistant was told it was still
  outlining. The newer copy of the draft now wins.
- **DeepSeek chats no longer fail after the first reply.** DeepSeek's
  models think before they answer, and when a request includes tools
  DeepSeek requires each earlier reply's thinking to be sent back in its
  own field, or it rejects the request. Conduit now sends it: the
  thinking from each tool round goes back as thinking, never as text, and
  earlier replies carry the field too. DeepSeek also accepts no
  "developer" messages, so Conduit's extra instructions (web search
  guidance, for one) now ride in the system message for DeepSeek.
- **Earlier thinking is no longer replayed as text to other providers.**
  When a tool round had to be rebuilt from the saved message, its
  reasoning went back to the model as if it had said it.
- **Hosted search can read the pages it finds.** With OpenRouter, OpenAI or
  Anthropic search, the model could find pages but not open them; it now
  gets the page-reading tool alongside the provider's search.
- **A later reply no longer calls earlier search results made up.** A reply
  that searched or read the web now says so in the history the next turn
  sees, so a follow-up without search doesn't mistake its cited findings
  for invented ones.
- **Asking to fix a page updates that page.** Requests like "clear the
  banner and put the cards in one row" now revise the existing page instead
  of writing a new one that lost the original's site permissions. "Build a
  one-page plan" now counts as making a document.
- **Home's Start a deck chip uses what you typed.** It starts a deck from
  the text in the ask box instead of opening an empty Slides page.
- **The inspector lists Research sources.** Its Sources tab shows a
  Research run's sources, cited ones first, instead of "No sources yet".
- **Waiting for you no longer uses up a turn's time.** Time spent on a tool
  approval or a question form doesn't count toward the turn time limit, so
  approving after a break carries on instead of ending the turn. While it
  waits, the status says "Waiting for your approval above" instead of
  "still working".

## [1.0.0-rc.6] - 2026-10-03

### Added

- **PDFs on the web are read.** Research, a workflow's Fetch page step and
  the model's page fetch now read PDFs (reports, budgets, papers) up to
  20 MB, the same way Documents imports one; a scanned PDF with no text
  counts as a page with nothing to read. On a long page or PDF, Research
  shows the model the opening plus the parts that match the questions,
  instead of only the first few pages.
- **Research.** Turn on Research in the composer's `+` menu (or pick it on
  Home) and ask a question that needs more than a quick search.
  - It first proposes a brief: the sub-questions it will answer, a scope,
    and a depth (Quick, Standard or Deep, each with its search, page and
    time limits). You edit and approve it before anything runs.
  - It then searches, reads the pages in full, and pulls out facts, each
    with the exact words from the page that support it. A fact counts only
    if those words are really on the page; the check is done by the app,
    not the model. It searches again for whatever is still unanswered.
  - The result is a report in your chat's documents: a summary, findings
    per sub-question, open questions, and a numbered list of sources, with
    every finding cited. The chat card shows the summary and how many
    sources were cited and read; Stop keeps what was found so far.
  - Page text only ever reaches a model call that has no tools, so a page
    that tries to give instructions can't make it search, fetch or save
    anything. Research needs web search turned on and isn't available in
    local-only mode.

### Security

- **Connector tools ask before they run unless they say they only read.**
  A tool from an MCP connector used to run without asking unless the
  connector declared it side-effecting with a field only Conduit reads, so
  tools on most third-party servers (writing files, sending messages,
  opening pull requests) ran unasked. Now a tool runs without asking only
  when it is marked read-only, by the standard MCP `readOnlyHint` or
  Conduit's own field; every other tool asks first. Connectors you already
  use may ask for tools that ran silently before; "Always" on the prompt
  remembers your answer, as before.
- **The model's page fetch no longer reaches your own network.** The
  `web_fetch` tool could be pointed at `localhost` or a private address, so
  a page could tell the model to read your router or another machine on
  your network. It now goes through the same checks as a workflow's Fetch
  page step: public https sites only, every redirect checked, with size and
  time limits. It also returns the page's title and readable text instead
  of raw HTML, which costs far fewer tokens; plain `http://` links are
  fetched over https.

### Fixed

- **A chat that searched a lot no longer stops without an answer.** After a
  turn's search limit, the search tool was taken away from the model; when
  it asked to search again anyway, those requests were dropped and the turn
  ended on whatever it had said so far ("Let me grab rental rates…"), with
  no answer and no error. Searches past the limit are now answered with
  "answer with what you have", and a model that ignores that twice ends with
  an error you can retry.
- **More searches per answer with a real search service.** With Exa,
  Tavily, Brave or SearXNG a turn can search 8 times (DuckDuckGo stays at
  3, since its empty results invite endless retries), and read 5 pages.
- **Search results show as sources.** Results from Exa, Tavily, Brave or
  SearXNG appear under each search in Activity and in Sources, and stay
  there when you reopen the chat. Before, every search said "0 sources".

## [1.0.0-rc.5] - 2026-10-03

### Changed

- **Saved apps are called personal apps.** The Apps page and the Home tile
  now say *personal apps*; the rail still says Apps.

- **Web search works on every model out of the box.** The local search
  backend now defaults to **Exa**, which returns real web results with no
  setup: it is free and rate-limited without a key, and an Exa key raises
  the limits. Queries go to Exa under its terms. Previously the default was
  DuckDuckGo's Instant Answer, which returns encyclopedia snippets and, for
  most searches, nothing. If you chose DuckDuckGo, it stays selected, and
  Settings → Web search offers a one-click switch to Exa.
- **OpenRouter has built-in web search.** With OpenRouter as the provider,
  search runs through OpenRouter's own web search, billed to the same key,
  and its sources and citations show up like any other provider's.

### Added

- **Get a search key in one click.** Settings → Web search has a link to
  get a key from Exa, Tavily or Brave, and to SearXNG's setup guide, each
  opening in your browser.

## [1.0.0-rc.4] - 2026-10-02

### Added

- **Home.** The app now opens on a Home page, first on the rail.
  - One ask box to start anything: ask for a deck and Slides opens with a
    storyline; anything else starts a chat. Quick starts sit underneath.
  - **Needs you** lists workflow approvals, workflow questions and memory
    suggestions waiting on you; it is hidden when nothing is.
  - **Pick up where you left off** shows your latest chats, decks and apps.
  - Every area of the app as a tile with a live count. An empty area shows an
    example to try; where the ask box can run it, a click puts it there.
  - A few ideas that work with your setup.
- **Go anywhere from the keyboard.** `Ctrl+1` to `Ctrl+9` (`⌘` on macOS) open
  Home, Chats, Apps, Slides, Documents, Library, Workflows, Connectors and
  Memory, and the command palette (`Ctrl+K`) has a "Go to" entry for each.

### Fixed

- **Remote connectors on the 2025 protocol connect again.** A server that
  refuses the newest MCP protocol version with an HTTP 400 (DeepWiki, for
  one) now gets the older handshake it supports, instead of showing as
  down.
- **A chat opened from another page starts at its latest message.** It could
  stop short when the conversation finished laying out after the jump to the
  bottom.
- **The Pitch deck idea opens in Slides.** It used to build a single HTML
  page in a chat; now it opens Slides with the story filled in, ready to
  start as a real deck.
- **Connector search tries again before it gives up.** A search of the
  official MCP registry that hits a network error, a timeout or a busy
  server is retried once, so a first search on a cold connection no longer
  fails.

## [1.0.0-rc.3] - 2026-10-02

### Added

- **Slides.** A new **Slides** section for presentations you build by
  asking. Describe the story (or ask for a deck in any chat) and the
  assistant drafts a storyline you approve, then builds the slides into one
  live deck: no new copy of the file for every change. The deck opens in a
  studio with the slide large in the middle and the chat beside it.
  - Ask for targeted changes; the assistant edits one slide at a time, or
    swaps a word across the whole deck.
  - **Script** shows every word of the deck as one document; type there or
    double-click text on a slide. Text you write is kept when the assistant
    rewrites a slide, unless you ask it to change that text.
  - **History** keeps a version for every change, labelled by your request,
    to restore at any time.
  - Two built-in themes, plus any theme the assistant designs for you.
  - **Present** full screen, with a separate presenter view (current and next
    slide, speaker notes, timer) to keep private while you share the slides.
  - **Export** as a single HTML file that presents itself in any browser, or
    as a PDF (Windows).
  - This version adds to your local database. If you later go back to
    rc.2 or earlier, that version can't read it and starts with an empty one
    (the old file is kept as a backup).

### Fixed

- **Provider names on Documents and in Settings.** The Documents page, the
  indexing consent dialog and the usage table showed a provider's internal id
  ("openrouter") instead of its name ("OpenRouter").

## [1.0.0-rc.2] - 2026-10-01

### Added

- **App settings.** Every saved app has a **Settings** page (the gear in the
  app's header, or ⋯ → Settings); the app keeps running behind it.
  - **Model:** choose which model answers the app's *Main* and *Quick*
    requests, or let them follow your active model. Only providers you've set
    up are offered. Switching to a new provider asks for permission again.
  - **Usage:** tokens per day for the last week, and a **daily limit for
    cloud models** (100,000 tokens by default). Past it, the app's model
    requests stop until midnight. Models on this computer are never limited.
  - **Data:** what the app keeps, key by key, with **Export data** (a JSON
    file) and **Clear data**.
  - **Permissions:** the sites and model providers the app may use, each one
    revocable.
  - **Activity:** a week of one-line records of the app's model requests, site
    requests and saved-data changes. Prompts, replies, addresses and saved
    values are never recorded.
- **Starter apps speak your language.** The eight starter apps show their text
  in the interface language, with numbers, dates and currencies formatted to
  match. The weather app's **Inputs** form is translated too.
- **Apps can ask for a quick model.** A page may mark a request as quick
  (short and cheap); it uses the app's *Quick* model.

### Changed

- **Byte sizes read naturally** ("100 bytes", was "100 byte").
- **Unit converter** accepts either decimal mark (2,5 or 2.5) and writes
  your language's own.
- **Updated dependencies,** including Tauri 2.12, React 19.3, Mermaid 12 and
  react-intl 12.

### Fixed

- **White-label branding on the new design.** The Branding form starts from
  the current colours instead of the retired theme's; a brand's main colour
  now reaches every accent (glows, tiles, hovers) instead of only some; and
  turning branding on loads your `brand.md` into the form, while turning it
  off no longer leaves the window branded.
- **Word documents keep their special characters** ("R&D", "Café") when
  added to Documents.

### Security

- **WebRTC is off in pages on Linux.** The webview now starts with WebKitGTK's
  WebRTC setting off, so a page's script can't open a WebRTC connection. On
  Ubuntu's WebKitGTK it was never available; this covers distributions whose
  WebKitGTK includes it.
- **Known issue: WebRTC on macOS.** Blocking WebRTC in pages still relies on
  the page's own script on macOS, which has no webview setting for it.

## [1.0.0-rc.1] - 2026-09-30

### Added

- **Apps.** Keep a page the assistant built: **Save as app** in the page's ⋯
  menu makes a copy you open from **Apps** on the rail, or from **Your apps**
  on the new-chat screen, and it keeps working after you delete the chat.
  Saving asks which of the page's site permissions to keep, one by one, and
  keeps none you don't tick. An app shows what it can reach in a status line
  Conduit draws outside the page; when the chat's page changes, the app offers
  **Update**. Rename, change the mark and category, or delete an app from its
  ⋯ menu.
- **Eight starter apps**, built in: a Pomodoro timer, a unit converter, Snake,
  a memory game, a world-capitals quiz, a budget tracker, and a weather
  dashboard and a currency converter that use live data (and ask before they
  connect). Add one from Apps, or press **Open app** on an idea that has one.
  A starter you added stays up to date with the version Conduit ships.
- **Pages can keep data.** A page or an app can store a little data between
  launches (up to 5 MB each), so a tracker keeps its entries. Saving a page as
  an app takes its data along. An app's status line shows how much it keeps,
  and **Clear data** removes it.
- **App settings.** A page can declare a few settings — a city, units — and
  Conduit draws the form behind an **Inputs** button. Changing them updates the
  running app without reloading it. The weather dashboard uses this for its
  city and units.
- **Pages can ask your AI model.** After you allow it for that page, a page or
  an app can send your model a prompt and get the answer back. The prompt
  names the provider and says when text would leave your device; allow it this
  once, always for that page, or not at all. The page gets text in and text
  out: no tools, chat history, memory or documents, and it never learns which
  model answered. Switching providers asks again; **Stop model access** turns
  it off for an app.
- **Ideas on the new-chat screen.** Things to try, by category, under the
  message box; picking one fills in the prompt. Your most recent apps sit above
  them.

- **Workflows.** A new Workflows page runs routines for you: fetch pages,
  search the web, have the model summarize, and save the result as a
  document. Start from a ready-made one (a morning briefing, a page
  summary, a topic watch), change what it fetches each time you run it,
  and open any run to see what each step did. Build your own in the step
  editor: add steps, reorder them, and pick what each step reads from a
  menu of earlier results (shown as chips in the text), with problems
  shown before you save. Open the document a run saved straight from the
  run. Schedule a workflow to run every day or on weekdays at a set time,
  or every few hours, and get a notification when it finishes; a run
  missed while Conduit was closed happens once when you open it. To keep
  schedules running with the window closed, Conduit can stay in the tray
  (offered once, the first time you switch a schedule on) and start in the
  tray when you sign in; both are off by default. Opening Conduit again
  while it's in the tray brings the window back. Stop a run in progress
  from its page, or every run from the tray menu, which shows how many are
  running; quitting mid-run asks first, and a stopped run is kept, marked
  as stopped. Turning a schedule on first shows everything the workflow
  will be allowed to do on its own (the sites it reads, web search, which
  model, saving documents) for you to approve. A scheduled run that needs
  more, after an edit or a settings change, pauses and asks: allow once,
  always allow, or don't allow. Each run has a time and token limit. A
  site or model that fails for a moment is tried again (twice for pages
  and searches, once for the model; choose per step), and a reply that
  should be JSON but isn't gets one more ask. A new step shows a desktop
  notification with text from earlier steps. Fixed a later step? Rerun
  from it: the steps before it aren't run again, their earlier results are
  reused, and the run keeps the values it started with. An "Ask me" step
  stops to ask you something, with answers to pick from or a box to type
  in, and the next steps use your answer; if nobody answers, it can fall
  back to an answer you set. A "Let the model use tools" step lets the
  model search the web, read pages, check the time or do arithmetic before
  it answers; a scheduled run asks you to approve those tools first. The
  summarize step still gets no tools.
- **Leave a document out of a chat.** In the composer's Documents menu, an
  attached collection expands to list its documents; untick one and that
  chat stops searching it, without deleting it. Documents added to the
  collection later are included automatically.
- **Point at a document with `#`.** Type `#` in the message box to pick any
  document by name, shown with its collection. That message searches only
  the documents you picked, even from collections the chat hasn't attached,
  and the sent message keeps showing what it referenced.

### Changed

- **A new look, in two modes.** One design, dark or light (or following your
  system), replaces the theme gallery and theme files. The rail is labeled and
  carries the name and mark; Ideas moved to the new-chat screen. You can still
  pick the main colour, per mode, in Settings → Appearance. If you used a theme
  that was only dark or only light, Conduit keeps that mode. Theme files you
  added are left on disk but no longer used.
- **The first few steps of a turn show as rows**, with the rest in the summary
  line.

### Security

- **Pages can't reach the app's own commands.** On Windows, the webview also
  loaded the app's internal command channel into every page's frame. The app
  already refused every call from a page, and now each page cuts that channel
  before any of its own script runs.
- **Known issue: WebRTC on macOS and Linux.** Blocking WebRTC in pages is done
  in the Windows webview only. On macOS and Linux a page's script could still
  reach a host through STUN/TURN; the fixes there haven't been built and
  verified yet.
- **HTML artifacts can't send data out through WebRTC.** The page's content
  security policy never covered WebRTC, so a page's script could reach any
  host through STUN/TURN even with network access off. Release builds
  weren't exposed, because they currently block artifact scripts entirely
  (a separate bug). This closes the hole before artifact scripts are
  re-enabled: on Windows it is blocked in the webview itself, and pages can
  no longer create WebRTC connections. If you allow remote images, fonts or styles from specific
  sites (Settings → Artifacts), changes to that list now apply after a
  restart.

### Fixed

- **Workflows and other pages no longer show a stray line on hover.** The
  chat's resize handles sat above pages drawn over the chat, so hovering
  lit an invisible line mid-page and dragging it resized the hidden
  sidebar.
- **A workflow run cut off by quitting no longer stays "running" forever.**
  On the next launch it's marked failed, with the reason.
- **Text boxes and dropdowns stand out from the page.** Their outline was
  barely darker than the background, so in the dark themes a field could
  look like empty space. Every theme now draws them with a clearly visible
  border, and a focused text box is easier to spot.
- **Interactive HTML artifacts work in installed builds.** Released builds
  blocked every script inside an HTML artifact, so calculators, charts,
  games and live-data pages showed only their static layout. Artifacts now
  load from their own sandboxed address, and their scripts run as intended.
- **Dropping a file on the message box attaches it on Windows.** Dropping
  anywhere else on the window still adds it to Documents. Conduit reads
  only files that were actually dropped on the window.
- **Retry retries.** The Retry button under a reply used to only delete it.
  It now asks again with the same question, attachments and referenced
  documents, and replaces the reply. It appears on the last reply only.
- **Japanese, Korean and Chinese input:** the Enter that confirms a
  conversion no longer sends the message.

## [0.1.0-rc.8] - 2026-09-27

### Added

- **The new layout in every language.** The side rail, the inspector, the
  composer's "+" menu, the redesigned pages and the network dialog are now
  translated into German, Spanish, French, Japanese, Brazilian Portuguese,
  Korean and Simplified Chinese. With **Side rail → Icons and labels**, a long
  label wraps onto a second line instead of being cut off.
- **Let a page reach any public site.** The network dialog has a
  **Let this page reach any public site** option, for this time or always,
  for pages that use many services. Every request still goes out without your
  cookies or sign-ins, is logged, and can never reach your computer or local
  network; local-only mode and the Settings switch still turn it off.

### Changed

- **Ideas, Documents, Library, Connectors and Memory pages redesigned.** Each
  has the same header — what the page is for, its main action on the right,
  and the longer explanation behind **How this works** — and uses the whole
  window. Documents lists your collections beside the one you picked, now
  showing the files inside it; Library shows a prompt or skill in full
  beside the list; Connectors shows a server's tools, prompts, resources and
  permissions beside the list; Memory puts suggestions waiting for you first.
  Ideas lists its categories on the left and fills the rest with ideas.

### Fixed

- **A page whose site moved keeps working.** When a site a page was allowed
  to use redirects to another one (api.frankfurter.app now sends requests to
  api.frankfurter.dev), Conduit asks about the new site instead of leaving
  the page without its data; allowing it resends the request. Redirects
  within the same site are followed without asking.

## [0.1.0-rc.7] - 2026-09-26

### Added

- **A new layout.** A side rail on the left takes you to Chats, Ideas,
  Documents, Library (your prompts and skills), Connectors, Memory and
  Settings; each is a full page instead of a pop-up, and a reply you are
  waiting on keeps running while you look. Settings keeps what you configure
  (providers, chat, web search, workspace, appearance, branding, privacy,
  about); the rest moved to the rail. **Settings → Appearance → Side rail**
  shows labels under the icons. Text that is new in this layout is in English
  for every language until the next translation pass.
- **The inspector.** The panel beside the chat now has three tabs: **Page**
  (the document or page, as before), **Activity** (every tool call, web
  search and site a turn used, with how long each took) and **Sources**
  (web sources and document citations). Instead of a card per tool call, a
  reply shows one line — "2 steps · 1 site" — that opens its Activity;
  anything that needs you, like an approval or a question, still appears in
  the chat.
- **One "+" in the composer.** Attach, web search, the workspace folder,
  documents, skills, connector prompts and resources, and chat settings are
  behind a single button; what is on for the chat shows as chips above the
  message, each removable.
- **Chat status.** The chat list shows which chat is running, or waiting on
  you, even while you are in another chat.

- **Ideas.** A new page on the side rail with things to try — a pomodoro timer,
  a live weather dashboard, flashcards, a Snake game, a logo — grouped by what
  you want to do. Each one starts a chat with the prompt filled in so you can
  change it before sending. Ideas that need something you haven't set up say
  what, and take you there; ideas this setup can't run (live data in
  local-only mode) stay out of the way. New chats show three ideas under the
  greeting until you've found your feet, onboarding ends with three to try,
  and a follow-up suggestion now and then points at something the reply could
  become ("Make it a dashboard", "Use live data"). What you've tried is
  remembered on this device only.

- Pages that fetch live data. An HTML page can now call public web APIs — a
  weather dashboard can show today's forecast instead of a made-up sample. The
  first time a page asks for a site, a banner names it; **Review** shows why
  the page says it needs the site, the request it is making and any data it
  would send. Allow it this once, always for that page, or not at all. The
  globe button above the page lists every site it declares or contacted, with
  each request. Requests go through Conduit rather than the page: https only,
  without your cookies or saved logins, never to your local network, and size-
  and rate-limited. The site does see your IP address. Local-only mode refuses
  every request, and **Settings → Artifact security** can turn the feature off
  and remove remembered permissions.

### Fixed

- **Local-only mode now blocks cloud providers in every chat.** It already
  switched off web search and cloud document indexing, but a chat that used
  tools — which is most chats, since the built-in tools are on by default —
  could still be answered by a cloud provider you had selected before turning
  local-only mode on. Every chat round, and the automatic summary that keeps a
  long conversation within the model's limit, now refuses a cloud provider while
  local-only mode is on; only a local provider such as Ollama or LM Studio can
  answer. The description under Settings → Privacy & data said the opposite and
  has been corrected in every language.

- Forms in HTML pages work. A search box, an "add item" form or a calculator
  built as a form did nothing when you pressed its button or Enter, because the
  page's sandbox blocks form submission before the page's own code hears about
  it. The page now gets the submit as it expects; nothing is sent anywhere.

## [0.1.0-rc.6] - 2026-09-22

### Added

- Your own documents, searchable from a chat. **Documents** in the sidebar is
  where you create a collection and add files to it — plain text, Markdown, CSV,
  Word documents and PDFs — or drag files from your desktop anywhere onto the
  window. Adding a large document shows its progress as it is indexed. Attach a
  collection to a chat from the composer and the assistant searches it while
  answering. Under your message, each document it drew on is named with the
  sections it used; click one to read the exact passage.

  Search combines two methods, because they fail in different places: one finds
  passages that mean the same thing as your question even when the words differ,
  the other finds exact terms like error codes, names and jargon that the first
  one is bad at.

  Indexing a document sends its text to the provider that embeds the collection,
  so you are asked before the first document goes to a given provider, and the
  dialog says plainly that the provider sees the complete contents of each file.
  Consent is remembered per provider, so agreeing to send documents to one does
  not quietly authorise another, and you can withdraw it from Documents at any
  time. Declining leaves the document unindexed and tells you so. With
  local-only mode on, a collection needs a local provider such as Ollama, and
  says why rather than falling back to the cloud.

  PDFs are read on your computer, not uploaded to be read, and a one-time notice
  explains that before the first one — including that a scanned PDF with no text
  layer will yield nothing. When a file cannot be read, the message names the
  actual reason: scanned, too large, unreadable, or took too long.

  A retrieved passage that looks like it is trying to issue instructions is
  refused and named rather than quietly handed to the model, the same rule
  connector resources already follow. If a collection cannot be searched for a
  turn — its provider lost its key, or local-only is on — you are told which one,
  instead of just getting a worse answer.

  Until you create a collection, the chat itself is unchanged: no new button in
  the composer, no dialog, and no extra work on any message you send.

- Ask for a picture and you get one. On OpenAI, Gemini and OpenRouter, a prompt
  that plainly asks for an image — "draw me a logo for my bakery" — generates
  one and saves it with the chat, where it appears in the thread and in the
  document panel. The image is stored locally, not linked from the provider, so
  it does not vanish when a remote URL expires.
  Because each image is billed, you are asked once before the first one, and
  none is ever generated without that confirmation. Declining still sends your
  message, just without offering the tool. Asking *about* image generation —
  "can you generate images?" — is a question, not a request, and costs nothing.
  Providers without an image endpoint are unchanged: no new button, no dialog,
  nothing to notice.

- The prompts and resources your connected servers offer are now reachable from
  the composer, not just their tools. A prompt picker fills in whatever
  arguments the prompt declares and drops the result into the composer, where
  you can read and edit it before sending. A resource picker attaches a
  document to the next message; what it contains is redacted, size-capped and
  checked before it reaches the model, and a resource that tries to issue
  instructions of its own is refused and named rather than quietly included.
  An attachment lasts one message, so nothing keeps riding along after you have
  moved on. Servers that offer only tools look exactly as they did.

### Fixed

- A saved prompt with variables — `{{name}}`, `{{language}}` — now asks you to
  fill them in when you insert it. Previously it went into the composer with the
  braces still in, for you to find and replace by hand.

## [0.1.0-rc.5] - 2026-09-15

### Added

- Six more providers: xAI, Z.ai, Moonshot AI, Qwen, Together AI and Fireworks
  AI. Each takes an API key like the others, and each has a base URL field for
  regional or self-hosted endpoints — Qwen and Moonshot default to their
  international endpoints.
- Anthropic and OpenAI have a base URL field too, so either can point at a
  compatible endpoint such as Z.ai's Anthropic-compatible API or a LiteLLM
  proxy. Hosted web search is only offered on the official endpoints.
- Themes go beyond colour. A theme now sets the type, corner radii, borders,
  elevation and motion as well as the palette, and one Theme picker in
  Settings → Appearance (and in first-run setup) chooses it. Six new themes
  join the three existing palettes: Amber Terminal, Green Phosphor, Amber
  Paper, Graphite, Editorial and High Contrast (AAA contrast).
- Your own themes: a `.theme.md` file in the app's `themes` folder extends a
  built-in theme with your colours. Theme files take hex colours and a fixed
  set of structural choices only — no CSS, no URLs. Settings → Appearance can
  create an example file to start from.
- A Reading font setting picks the face for assistant replies — sans, serif or
  whatever the theme uses.
- Optional automatic updates. Settings → About gains an Automatic updates
  choice: only when you check (the default, unchanged), tell me when an update
  is available — checked shortly after launch and then daily — or install when
  you quit, which also downloads and verifies the update in the background —
  never while a reply is streaming. Turning update checks off still means no
  network request at all.
  Automatic is not offered for the Linux `.deb`, which would need a password
  prompt after the window has closed.
- The sidebar can be resized by dragging its edge, from the keyboard, or reset
  with a double-click; dragging it small enough closes it.
- A settings button in the title strip opens Settings on the section you were
  last on, and its menu jumps straight to Providers, Chat defaults, Connectors,
  Appearance, Privacy, diagnostics export and About.
- Search in Settings: type a setting's name and the section list narrows to
  where it lives, and opening a result scrolls to and highlights it.
- A keyboard shortcuts sheet (`Ctrl+/`, `⌘/` on macOS) lists every shortcut.
  Three of them — Fork, Copy last message and Switch provider — were not
  written down anywhere before.
- Every conversation in the sidebar has a ⋯ menu, reachable from the keyboard
  with Shift+F10 or the context-menu key, and conversations can be renamed
  from it or by double-clicking. Renaming used to work only on the open chat.
- The artifact panel can be expanded (`Ctrl+Shift+E`) to take everything but a
  narrow chat column, and restored to the exact layout you had. Its width is no
  longer capped at 560px, so HTML artifacts stop rendering at phone width.
- While the assistant writes a document you can see it happening: the chat, the
  tool card and the document panel show the title, the line count and the size
  as they grow, and a "still working" note appears if the provider goes quiet.
  An optional Live preview renders the document as it is written.
- Documents too long for one reply can now be written at all. The assistant
  saves the structure first and fills it in section by section, the chat counts
  down the sections left, and the preview marks the ones not written yet. If the
  turn runs out of time part-way, the document is kept as far as it got and a
  Continue building button picks it up where it stopped.
- Revising a document changes only the part that differs instead of rewriting
  the whole thing, so edits are faster and cost less.

### Changed

- Settings sections are grouped under Models, Assistant and App.
- A chat with no artifacts opens without the empty artifact panel; the panel
  opens once there is something to show. A panel you closed stays closed.
- Markdown and text artifacts are set at a readable line length in a wide
  panel, with tables allowed to run wider.
- The window title names the open conversation, so the taskbar and Alt-Tab can
  tell windows apart.
- The Settings gear, `Ctrl+,`, the command palette and the sidebar menu all
  open the same section. The sidebar's Settings item used to open Appearance
  while its own `Ctrl+,` hint opened Providers.
- The command palette has an entry for every Settings section.
- A turn ends as soon as the document is saved, instead of spending another
  5–30 seconds having the model confirm what it just wrote. Settings → Chat
  defaults → Finish after writing a document turns this off.
- Replies are no longer cut short by a low default output limit: Anthropic sent
  4,096 tokens' worth whenever no limit was set — a few hundred lines of HTML —
  and Gemini capped every reply at 8,192. Each model's own limit applies now.
- The turn time limit no longer stops a reply that is still arriving, and it
  gives a document more time for as long as it keeps saving progress.

### Fixed

- Picking a cloud provider in first-run setup or Settings before the provider
  list had finished loading — or when it failed to load — left local-only mode
  on, so the first message failed with an error about a setting the user had
  never seen. Local-only is now turned off for any cloud provider, whether or
  not the list has arrived.
- The model menu labelled models from OpenRouter, Groq, DeepSeek, Mistral and
  other cloud providers "self-hosted" whenever it had no price for them.
- On a narrow window the sidebar and artifact panel were hidden and their
  toggles did nothing, so no conversation or artifact could be reached with a
  mouse. They now open as overlays over the chat.
- Closing Settings within a quarter of a second of changing something could
  lose the change, and a late save could overwrite the language chosen during
  first-run setup.
- Dragging the artifact panel's edge trailed the pointer, and its arrow keys
  moved the separator the wrong way.
- A collapsed sidebar animated shut on every launch.
- Menus behave the same everywhere: they take focus, respond to arrow keys,
  close on Escape and stay on-screen. The composer's folder menu could not be
  closed with Escape.
- Buttons inside a hidden sidebar or panel could still be reached with Tab.
- Switching chats briefly showed the previous chat's artifact count on the
  panel button.
- Artifact tab names were cut to nothing at every panel width.
- A document cut off by the output limit used to fail with a message about a
  missing field and vanish. The reply now says which document was cut off and
  which limit it hit, and offers to retry without the limit. A model that
  spends its whole limit thinking is told to think less and tried once more,
  and a provider that gives up on a long silent reply gets it in parts.
- Switching chats while a reply was arriving left every later message queued
  and unsent, in every chat, until the app restarted.
- Keyboard shortcuts stopped working after clicking inside an HTML preview.
- Clearing Max tokens, temperature or the user instructions in Settings put the
  old value straight back.
- Searching a large project folder could run for minutes and use up the turn.
- Ollama never received tool definitions, so it could not use tools at all.
- The chat column could be scrolled sideways, tool cards printed whole files,
  and notifications covered the document panel's toolbar.

## [0.1.0-rc.4] - 2026-09-12

### Added

- First-run setup now opens by asking for your language, theme, palette and
  text size, so the rest of it is readable before it explains anything. It also
  gains a step for the settings the welcome text makes promises about —
  local-only mode, where API keys are stored, update checks and diagnostics —
  and ends on a review of what was actually configured.
- The interface is available in German, Spanish, French, Japanese, Brazilian
  Portuguese, Korean and Simplified Chinese. Pick a language in Settings →
  Appearance, or leave it on System to follow the OS. The choice also sets the
  language the assistant replies in, unless you write to it in another
  language.
- Japanese, Chinese and Korean text is drawn with the platform's own font for
  that language rather than whichever font the browser happened to pick, so
  kanji are not rendered in Chinese letterforms.
- Dates, times, number grouping, file sizes and sorting now follow the language
  you picked rather than the machine's region. A German reader gets German
  month names and `2,5 MB`, not `2.5 MB`.

### Changed

- File sizes read `4.2 kB` rather than `4.2 KB`, and context windows read
  `200K` rather than `200k` — both are the standard forms for the reader's
  locale rather than hardcoded English.
- Settings panes no longer print their own name twice, and their forms are
  capped to a readable width instead of stretching a dropdown across the whole
  sheet to hold the word "Dark".

### Fixed

- Choosing a cloud provider while local-only mode was on left the app unable to
  answer anything: because local-only defaults to on and the default provider is
  a cloud one, a fresh install that followed setup as written failed on its
  first message with an error naming a setting the user had never seen.
  Choosing a cloud provider now turns local-only off, and says so.
- The first-run screen could render with its heading, step list and language
  picker above the top of the window, with no way to scroll up to them.
- Errors during first-run setup were silent. Testing a connection with no key
  saved, or a keychain write that failed, reported nothing at all.
- The allowed- and blocked-domain boxes showed a literal `&#10;` in their
  placeholder text in German, Spanish and French instead of a line break.
- Truncated text — folder names, tool-call summaries, the workspace-folder chip
  — now shows its full value on hover instead of ending in an ellipsis with no
  way to read the rest.
- The connector consent dialog described a tool's permission level with a
  sentence assembled in the backend, so it could not be translated. It is built
  from the permission level and the tool's own description now.

## [0.1.0-rc.3] - 2026-09-06

### Added

- Conversation pin, archive, and one-level folders in the history rail.
- Agent run-control (t1-2): follow-up message queue while a turn runs, interrupt/steer
  mid-loop, per-tool approval memory (this chat / always), and native `ask_user` forms.
- Per-chat `SKILL.md` skill packages.
- User-approved encrypted memory, with a queued `remember` tool and an
  inspectable list of what has been stored.
- Remote MCP over streamable HTTP, including CIMD OAuth and one-click install
  from the official registry.
- Context gauge that measures next-request prompt fill rather than summed turn
  usage, with automatic compaction that journals older turns into a summary as
  the chat nears the model window.
- A segment timeline so thinking, tool calls, and final answers render in the
  order they happened.

### Fixed

- Thoughts and tool calls stay above the streamed answer. Empty content stubs
  were opening a text timeline slot before reasoning arrived, which pushed the
  Thought chip and tools below the answer on GLM-style streams.
- The updater manifest is uploaded without PATCHing the release.

### Changed

- Always-show-reasoning is now on by default.
- Dependency updates: the react, tauri, vite/vitest, js-minor-patch, and
  rust-minor-patch groups, `infer` 0.19.0 to 0.22.0, and the GitHub Actions
  group.

## [0.1.0-rc.2] - 2026-09-02

### Added

- Pluggable local web-search backends (DuckDuckGo Instant Answer default, plus
  Tavily, Brave, and SearXNG) and Anthropic hosted web search on Auto.
- Vision: image attachments are sent to models that accept them.
- Per-conversation generation controls and custom instructions.
- Dedicated web-search settings section (Auto / Hosted / Local).
- Conversation export as Markdown and JSON.
- Mermaid diagrams and KaTeX math in chat markdown.
- Opt-in workspace folder tools and a workspace chip in chat.
- Message edit-and-resend, including mid-thread fork.
- Runtime and build-time white-label branding.
- Orange-Dark palette.

### Fixed

- Tool-using streams stay a single assistant turn instead of splitting into
  duplicate bubbles.
- Release packaging: Cargo version follows the tag; the smoke build runs
  without a signing key.

## [0.1.0-rc.1] - 2026-08-22

First packaged release candidate. Unsigned installers for Windows, macOS
(Apple silicon and Intel), and Linux, with updater-signed payloads.

### Added

- Initial public release: AGPL-3.0 licensing, contributor documentation, and
  third-party attribution.

[Unreleased]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.21...HEAD
[1.0.0-rc.21]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.20...v1.0.0-rc.21
[1.0.0-rc.20]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.19...v1.0.0-rc.20
[1.0.0-rc.19]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.18...v1.0.0-rc.19
[1.0.0-rc.18]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.17...v1.0.0-rc.18
[1.0.0-rc.17]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.16...v1.0.0-rc.17
[1.0.0-rc.16]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.15...v1.0.0-rc.16
[1.0.0-rc.15]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.14...v1.0.0-rc.15
[1.0.0-rc.14]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.13...v1.0.0-rc.14
[1.0.0-rc.13]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.12...v1.0.0-rc.13
[1.0.0-rc.12]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.11...v1.0.0-rc.12
[1.0.0-rc.11]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.10...v1.0.0-rc.11
[1.0.0-rc.10]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.9...v1.0.0-rc.10
[1.0.0-rc.9]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.8...v1.0.0-rc.9
[1.0.0-rc.8]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.7...v1.0.0-rc.8
[1.0.0-rc.7]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.6...v1.0.0-rc.7
[1.0.0-rc.6]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.5...v1.0.0-rc.6
[1.0.0-rc.5]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.4...v1.0.0-rc.5
[1.0.0-rc.4]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.3...v1.0.0-rc.4
[1.0.0-rc.3]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.2...v1.0.0-rc.3
[1.0.0-rc.2]: https://github.com/runningpixels/conduit/compare/v1.0.0-rc.1...v1.0.0-rc.2
[1.0.0-rc.1]: https://github.com/runningpixels/conduit/compare/v0.1.0-rc.8...v1.0.0-rc.1
[0.1.0-rc.8]: https://github.com/runningpixels/conduit/compare/v0.1.0-rc.7...v0.1.0-rc.8
[0.1.0-rc.7]: https://github.com/runningpixels/conduit/compare/v0.1.0-rc.6...v0.1.0-rc.7
[0.1.0-rc.6]: https://github.com/runningpixels/conduit/compare/v0.1.0-rc.5...v0.1.0-rc.6
[0.1.0-rc.5]: https://github.com/runningpixels/conduit/compare/v0.1.0-rc.4...v0.1.0-rc.5
[0.1.0-rc.4]: https://github.com/runningpixels/conduit/compare/v0.1.0-rc.3...v0.1.0-rc.4
[0.1.0-rc.3]: https://github.com/runningpixels/conduit/compare/v0.1.0-rc.2...v0.1.0-rc.3
[0.1.0-rc.2]: https://github.com/runningpixels/conduit/compare/v0.1.0-rc.1...v0.1.0-rc.2
[0.1.0-rc.1]: https://github.com/runningpixels/conduit/releases/tag/v0.1.0-rc.1
