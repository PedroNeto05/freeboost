// Script clássico no <head>: aplica a escolha antes da primeira pintura, sem esperar o bundle.
(() => {
  let saved;
  try {
    saved = JSON.parse(localStorage.getItem("freeboost-settings") ?? "null")?.state?.theme;
  } catch {
    // A preferência pode estar corrompida ou o armazenamento pode estar indisponível.
  }
  let theme = "dark";
  if (saved === "light" || saved === "dark-green") theme = saved;
  if (saved === "system" && window.matchMedia("(prefers-color-scheme: light)").matches) theme = "light";

  const root = document.documentElement;
  root.dataset.theme = theme;
  root.classList.toggle("dark", theme !== "light");
})();
