// La pestana nueva (CAE-119). Lo de Ferraria llega en window.FERRARIA (colores.js); lo de Edge, por sus API.
const ferraria = window.FERRARIA || {};

for (const [rol, valor] of Object.entries(ferraria.colores || {})) {
  document.documentElement.style.setProperty("--" + rol, valor);
}

if (ferraria.fondo) {
  const img = new Image();
  img.onload = () => {
    document.body.style.setProperty("--fondo", `url("${ferraria.fondo}")`);
    document.body.classList.toggle("chico", img.naturalWidth < 1600);
    document.body.classList.add("con-fondo");
  };
  img.src = ferraria.fondo;
}

// El reloj
const dos = (n) => String(n).padStart(2, "0");
function reloj() {
  const ahora = new Date();
  document.getElementById("horas").textContent = dos(ahora.getHours());
  document.getElementById("minutos").textContent = dos(ahora.getMinutes());
  document.getElementById("mes").textContent = ahora.toLocaleString("en-US", { month: "long" }).toUpperCase();
  document.getElementById("dia").textContent = ahora.getDate();
  document.getElementById("semana").textContent = ahora.toLocaleString("en-US", { weekday: "long" });
}
reloj();
setInterval(reloj, 1000);

// El buscador: una direccion se abre, lo demas se busca con el buscador que tenga Edge
const texto = document.getElementById("texto");
document.getElementById("buscador").addEventListener("submit", (e) => {
  e.preventDefault();
  const q = texto.value.trim();
  if (!q) return;
  const direccion = /^[a-z]+:\/\//i.test(q) ? q : /^[^\s]+\.[a-z]{2,}(\/\S*)?$/i.test(q) ? "https://" + q : null;
  if (direccion) {
    location.href = direccion;
  } else if (window.chrome && chrome.search) {
    chrome.search.query({ text: q, disposition: "CURRENT_TAB" });
  } else {
    location.href = "https://www.bing.com/search?q=" + encodeURIComponent(q);
  }
});
texto.focus();

// Los mas visitados
const icono = (url) =>
  window.chrome && chrome.runtime && chrome.runtime.getURL
    ? chrome.runtime.getURL(`/_favicon/?pageUrl=${encodeURIComponent(url)}&size=64`)
    : "";
function accesos(sitios) {
  const caja = document.getElementById("accesos");
  for (const s of sitios.slice(0, 8)) {
    const a = document.createElement("a");
    a.className = "acceso";
    a.href = s.url;
    a.title = s.title || s.url;
    const nombre = document.createElement("span");
    nombre.textContent = s.title || new URL(s.url).hostname;
    const circulo = document.createElement("span");
    circulo.className = "icono";
    const img = document.createElement("img");
    img.alt = "";
    // Sin icono, la inicial
    img.onerror = () => (circulo.textContent = (nombre.textContent || "?").charAt(0).toUpperCase());
    img.src = icono(s.url);
    circulo.append(img);
    a.append(circulo, nombre);
    caja.append(a);
  }
}
if (window.chrome && chrome.topSites) {
  chrome.topSites.get(accesos);
} else if (ferraria.prueba) {
  accesos(ferraria.prueba);
}
