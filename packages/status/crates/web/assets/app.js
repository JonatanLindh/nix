// A live update sets every element to what the server rendered, which knows
// nothing of the fold-outs opened here: open them again (by id) before the
// browser paints. And if updates stop coming, say so rather than show old
// numbers as if they were new.
const open = new Set();
let last = Date.now();

// The keyboard's Enter and Space on a summary are clicks too
document.addEventListener("click", ({ target }) => {
  const details = target.closest("summary")?.parentElement;
  if (!details?.id) return;
  // Before it's toggled
  if (details.open) open.delete(details.id);
  else open.add(details.id);
});

new MutationObserver(() => {
  last = Date.now();
  for (const id of open) {
    const details = document.getElementById(id);
    if (details && !details.open) details.open = true;
  }
}).observe(document.documentElement, { attributeFilter: ["open"], childList: true, characterData: true, subtree: true });

setInterval(() => {
  const late = document.getElementById("late");
  if (late) late.hidden = !document.querySelector("[data-live]") || Date.now() - last < 90_000;
}, 5_000);
