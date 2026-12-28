// Everything here is about the demo. The page itself needs no script.
const $ = (id) => document.getElementById(id);
const start = $("start"), mouth = start.parentElement, toml = $("toml");
const picked = (name) => document.querySelector(`input[name=${name}]:checked`).value;
// A small screen gets the demo as a page of its own; the link does that.
const small = matchMedia("(max-width: 699px)");
let frame, app, waiting;

const address = (wish = {}) =>
  `demo/?${new URLSearchParams({ theme: picked("theme"), mode: picked("mode"), ...wish })}`;

function begin(then) {
  if (then) waiting = then;
  if (frame) return app && then && run();
  frame = document.createElement("iframe");
  frame.src = address();
  frame.title = "navgator demo";
  frame.allow = "clipboard-write";
  mouth.append(frame);
  start.hidden = true;
}

function run() {
  waiting?.(app);
  waiting = undefined;
}

/** Do something in the demo, and start it first when needed. */
function inDemo(then) {
  $("demo").scrollIntoView({ block: "start" });
  begin((app) => {
    then(app);
    frame.focus();
    app.focus();
  });
}

function show(what) {
  $("wrong").textContent = app.show(what) ?? "";
  for (const button of $("sets").children) button.setAttribute("aria-pressed", button.dataset.show === what);
}

start.addEventListener("click", (event) => {
  if (small.matches || event.metaKey || event.ctrlKey) return;
  event.preventDefault();
  inDemo(() => {});
});

document.addEventListener("navgator:ready", () => {
  app = frame.contentWindow.navgator;
  // They may have chosen another look while it loaded.
  app.look(picked("theme"), picked("mode"));
  for (const id of ["sets", "tries", "config", "leave"]) $(id).hidden = false;
  $("hint").textContent = "Press Esc to leave.";
  frame.contentWindow.addEventListener("pointermove", (event) => {
    const box = frame.getBoundingClientRect();
    look(box.left + event.clientX, box.top + event.clientY);
  });
  run();
});

document.addEventListener("navgator:changed", ({ detail }) => {
  for (const name of ["theme", "mode"]) {
    const input = document.querySelector(`input[name=${name}][value="${detail[name]}"]`);
    if (input) input.checked = true;
  }
  if (document.activeElement !== toml) toml.value = detail.config;
});

// In the app, Esc closes the panel. Here it gives the keyboard back.
document.addEventListener("navgator:hide", () => $("leave").focus());
$("leave").addEventListener("click", () => $("more").scrollIntoView());

document.addEventListener("change", ({ target }) => {
  if (target.name !== "theme" && target.name !== "mode") return;
  start.href = address();
  app?.look(picked("theme"), picked("mode"));
});

let typing;
toml.addEventListener("input", () => {
  clearTimeout(typing);
  typing = setTimeout(() => ($("wrong").textContent = app.setConfig(toml.value) ?? ""), 300);
});

for (const code of document.querySelectorAll("code[data-search]")) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "chip";
  button.dataset.search = code.dataset.search;
  button.textContent = code.textContent;
  code.replaceWith(button);
}
for (const button of document.querySelectorAll(".needs")) button.hidden = false;

document.addEventListener("click", ({ target }) => {
  const button = target.closest?.("[data-search], [data-show]");
  if (!button) return;
  const { search, show: what } = button.dataset;
  if (small.matches) return location.assign(address(what ? { show: what } : { search }));
  inDemo((app) => {
    if (what) return show(what);
    if ($("sets").firstElementChild.getAttribute("aria-pressed") !== "true") show("projects");
    app.search(search);
  });
});

// ---------------------------------------------------------------- the eyes

// They follow the mouse and the keyboard, blink, and doze off. A click makes them
// squint, and too many make them dizzy.
const eyes = document.querySelector(".eyes");
const still = matchMedia("(prefers-reduced-motion:reduce)");
let pokes = 0, poked = 0, dozing;

function look(x, y) {
  const box = eyes.getBoundingClientRect();
  const dx = x - box.left - box.width / 2, dy = y - box.top - box.height / 2;
  const far = Math.max(Math.hypot(dx, dy), 60);
  eyes.style.setProperty("--x", `${(dx / far) * 6}px`);
  eyes.style.setProperty("--y", `${(dy / far) * 5}px`);
  wake();
}

function wake() {
  eyes.classList.remove("asleep");
  clearTimeout(dozing);
  dozing = setTimeout(() => eyes.classList.add("asleep"), 45_000);
}

/** Close them for a moment. */
function shut(time) {
  eyes.classList.add("shut");
  setTimeout(() => eyes.classList.remove("shut"), time);
}

function blink() {
  if (!still.matches && !document.hidden) shut(120);
  // Nobody blinks like a clock, and some blinks come twice.
  setTimeout(blink, Math.random() < 0.15 ? 250 : 2500 + Math.random() * 5000);
}

eyes.addEventListener("pointerdown", ({ timeStamp }) => {
  pokes = timeStamp - poked < 800 ? pokes + 1 : 1;
  poked = timeStamp;
  shut(160);
  if (pokes < 5 || still.matches) return;
  pokes = 0;
  eyes.classList.add("dizzy");
  setTimeout(() => eyes.classList.remove("dizzy"), 1600);
});
addEventListener("pointermove", ({ clientX, clientY }) => look(clientX, clientY), { passive: true });
addEventListener("focusin", ({ target }) => {
  const box = target.getBoundingClientRect();
  look(box.left + box.width / 2, box.top + box.height / 2);
});
wake();
setTimeout(blink, 3000);
