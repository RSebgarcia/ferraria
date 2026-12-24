//! Las cuentas del lanzador (CAE-58), sin ventanas: que modo pide lo escrito, que tan bien coincide cada cosa y
//! la calculadora. El puntaje es el de Stellaria.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modo {
    Apps,
    Acciones,
    Fondos,
    Variantes,
    Esquemas,
    Atajos,
    Emojis,
    Portapapeles,
    /// Lo que va despues de ">" lo hace la consola (CAE-184)
    Consola,
}

/// Las palabras que abren cada modo despues de "/", en ingles y en castellano, sin acentos. Alcanza con las
/// primeras letras si sigue un espacio; si no, con la palabra hasta el largo indicado.
const PALABRAS: [(Modo, usize, &[&str]); 6] = [
    (Modo::Fondos, 4, &["wall", "fondo"]),
    (Modo::Emojis, 5, &["emoji"]),
    (Modo::Portapapeles, 4, &["clip", "portapapeles"]),
    (Modo::Atajos, 4, &["shortcut", "keys", "atajo"]),
    (Modo::Variantes, 7, &["variant"]),
    (
        Modo::Esquemas,
        5,
        &["scheme", "colo", "esquema", "theme", "tema"],
    ),
];

/// El modo y lo que hay que buscar en el.
pub fn entender(escrito: &str) -> (Modo, String) {
    if let Some(r) = escrito.strip_prefix(':') {
        return (Modo::Emojis, r.trim().into());
    }
    if let Some(r) = escrito.trim_start().strip_prefix('>') {
        return (Modo::Consola, r.trim().into());
    }
    let Some(resto) = escrito.trim_start().strip_prefix('/') else {
        return (Modo::Apps, escrito.trim().into());
    };
    let (orden, texto) = resto.split_once(char::is_whitespace).unwrap_or((resto, ""));
    let clave = normal(orden);
    // "/pdf", "/games", "/agenda": los contesta la busqueda de siempre
    if grupo(&clave).is_some() || ["agenda", "mail"].contains(&clave.as_str()) {
        return (Modo::Apps, escrito.trim().into());
    }
    for (modo, largo, palabras) in PALABRAS {
        let empieza = palabras.iter().any(|p| clave.starts_with(p));
        if empieza && (resto.len() > orden.len() || clave.len() >= largo) {
            return (modo, texto.trim().into());
        }
    }
    (Modo::Acciones, resto.trim().into())
}

/// Si lo buscado (ya normalizado) es el principio de una palabra del titulo y lo que sigue.
pub fn nombra(titulo: &str, buscado: &str) -> bool {
    let t = normal(titulo);
    t.starts_with(buscado) || t.contains(&format!(" {buscado}"))
}

/// En minuscula y sin acentos.
pub fn normal(t: &str) -> String {
    t.chars()
        .flat_map(char::to_lowercase)
        // Los acentos sueltos (la forma descompuesta)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Cuanto se parece `texto` a lo buscado (ya normalizado). 0 = nada. Gana el que empieza igual; despues, una
/// palabra de adentro; despues, las letras salteadas en orden.
pub fn puntaje(texto: &str, buscado: &str) -> f32 {
    if buscado.is_empty() {
        return 1.0;
    }
    let donde: Vec<char> = normal(texto).chars().collect();
    let que: Vec<char> = buscado.chars().collect();
    let largo = donde.len() as f32;
    if let Some(i) = donde.windows(que.len()).position(|v| v == que) {
        if i == 0 {
            return 1000.0 - largo;
        }
        let palabra = donde[i - 1].is_whitespace() || "-_.(".contains(donde[i - 1]);
        return if palabra { 800.0 } else { 600.0 } - i as f32 - largo * 0.1;
    }
    let (mut lugar, mut huecos) = (0, 0);
    for c in que {
        let Some(n) = donde[lugar..].iter().position(|&d| d == c) else {
            return 0.0;
        };
        huecos += n;
        lugar += n + 1;
    }
    (300.0 - huecos as f32 * 8.0 - largo * 0.1).max(1.0)
}

// --- Calculadora ---

/// El resultado, si lo escrito es una cuenta. Acepta coma decimal, x, × y ÷. "100+10%" da 110; "%" solo divide
/// por 100, y entre dos numeros es el resto.
pub fn calcular(t: &str) -> Option<f64> {
    let mut v: Vec<char> = Vec::new();
    for c in t.chars().filter(|c| !c.is_whitespace()) {
        v.push(match c {
            ',' => '.',
            'x' | 'X' | '×' => '*',
            '÷' => '/',
            '0'..='9' | '.' | '+' | '-' | '*' | '/' | '%' | '^' | '(' | ')' => c,
            _ => return None,
        });
    }
    // Un numero suelto (o con signo) no es una cuenta
    if !v.iter().skip(1).any(|c| "+-*/%^".contains(*c)) {
        return None;
    }
    let mut c = Cuenta { v, i: 0, hondo: 0 };
    let r = c.suma()?;
    (c.i == c.v.len() && r.is_finite()).then_some(r)
}

struct Cuenta {
    v: Vec<char>,
    i: usize,
    hondo: u32,
}

impl Cuenta {
    fn ver(&self) -> Option<char> {
        self.v.get(self.i).copied()
    }

    fn toma(&mut self, opciones: &str) -> Option<char> {
        let c = self.ver().filter(|c| opciones.contains(*c))?;
        self.i += 1;
        Some(c)
    }

    fn suma(&mut self) -> Option<f64> {
        // Pegar miles de parentesis no tiene que voltear el programa
        self.hondo += 1;
        if self.hondo > 64 {
            return None;
        }
        let mut r = self.producto()?.0;
        while let Some(op) = self.toma("+-") {
            let (n, por_ciento) = self.producto()?;
            let n = if por_ciento { r * n } else { n };
            r += if op == '+' { n } else { -n };
        }
        self.hondo -= 1;
        Some(r)
    }

    /// El valor, y si es un porcentaje suelto ("10%").
    fn producto(&mut self) -> Option<(f64, bool)> {
        let (mut r, mut por_ciento) = self.signo()?;
        while let Some(op) = self.toma("*/%") {
            let n = self.signo()?.0;
            por_ciento = false;
            r = match op {
                '*' => r * n,
                '/' => r / n,
                _ => r % n,
            };
        }
        Some((r, por_ciento))
    }

    /// -2^2 da -4, como en las calculadoras cientificas.
    fn signo(&mut self) -> Option<(f64, bool)> {
        let mut menos = false;
        while let Some(s) = self.toma("+-") {
            menos ^= s == '-';
        }
        let (r, p) = self.potencia()?;
        Some((if menos { -r } else { r }, p))
    }

    fn potencia(&mut self) -> Option<(f64, bool)> {
        let mut r = self.numero()?;
        if self.toma("^").is_some() {
            self.hondo += 1;
            if self.hondo > 64 {
                return None;
            }
            r = r.powf(self.signo()?.0);
            self.hondo -= 1;
        }
        // "%" es porcentaje si despues no viene otro numero
        let sigue = self.v.get(self.i + 1);
        let resto = sigue.is_some_and(|c| c.is_ascii_digit() || "(.".contains(*c));
        if !resto && self.toma("%").is_some() {
            return Some((r / 100.0, true));
        }
        Some((r, false))
    }

    fn numero(&mut self) -> Option<f64> {
        if self.toma("(").is_some() {
            let r = self.suma()?;
            self.toma(")")?;
            return Some(r);
        }
        let desde = self.i;
        while self.ver().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.i += 1;
        }
        let t: String = self.v[desde..self.i].iter().collect();
        t.parse().ok()
    }
}

/// Hasta 10 decimales, sin ceros de mas.
pub fn numero(v: f64) -> String {
    if v != 0.0 && !(1e-9..1e15).contains(&v.abs()) {
        return format!("{v:e}");
    }
    let t = format!("{v:.10}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0" } else { t }.into()
}

/// Lo que pide una palabra con "/" (CAE-127): solo apps, solo carpetas o archivos de esas extensiones.
#[derive(Clone, Debug, PartialEq)]
pub enum Filtro {
    Apps,
    /// Los juegos de Steam
    Juegos,
    /// La configuracion y las herramientas de Windows (CAE-129)
    Ajustes,
    Carpetas,
    /// Buscar en YouTube Music (CAE-136)
    YouTube,
    Extensiones(Vec<String>),
}

/// Los grupos que tienen nombre; cualquier otra palabra es una extension ("/rpp").
const GRUPOS: [(&[&str], &[&str]); 10] = [
    (&["pdf"], &["pdf"]),
    (&["xls", "excel"], &["xlsx", "xlsm", "xlsb", "xls", "csv"]),
    (
        &["doc", "word"],
        &["docx", "doc", "odt", "rtf", "txt", "md"],
    ),
    (&["ppt", "powerpoint"], &["pptx", "ppt", "odp"]),
    (&["pbi", "powerbi"], &["pbix", "pbit", "pbip"]),
    (
        &["img", "image", "foto", "imagen", "pic"],
        &["jpg", "jpeg", "png", "gif", "webp", "heic", "bmp", "svg"],
    ),
    (&["video", "vid"], &["mp4", "mkv", "mov", "avi", "webm"]),
    (
        &["music", "audio", "musica", "song"],
        &["mp3", "flac", "wav", "ogg", "m4a"],
    ),
    (&["zip", "comprimido"], &["zip", "rar", "7z"]),
    (&["txt", "texto", "text"], &["txt", "md", "log"]),
];

/// Lo que quiere decir esa palabra (ya normalizada), si tiene un nombre.
fn grupo(w: &str) -> Option<Filtro> {
    Some(match w {
        "app" | "apps" | "programa" => Filtro::Apps,
        "game" | "games" | "juego" | "juegos" | "steam" => Filtro::Juegos,
        "settings" | "setting" | "config" | "configuracion" | "ajustes" | "windows" => {
            Filtro::Ajustes
        }
        "folder" | "folders" | "dir" | "carpeta" | "carpetas" => Filtro::Carpetas,
        "yt" | "ytm" | "youtube" | "ytmusic" => Filtro::YouTube,
        _ => {
            let (_, e) = GRUPOS.iter().find(|(n, _)| n.contains(&w))?;
            Filtro::Extensiones(e.iter().map(|e| e.to_string()).collect())
        }
    })
}

/// Separa la palabra con "/" de lo demas: "/pdf ventas" -> (Some(pdf), "ventas"). Va en cualquier lugar.
pub fn filtro(t: &str) -> (Option<Filtro>, String) {
    let mut filtro = None;
    let mut resto = Vec::new();
    for p in t.split_whitespace() {
        match p.strip_prefix('/').map(normal) {
            Some(w)
                if filtro.is_none() && !w.is_empty() && w.chars().all(char::is_alphanumeric) =>
            {
                filtro = grupo(&w).or(Some(Filtro::Extensiones(vec![w])));
            }
            _ => resto.push(p),
        }
    }
    (filtro, resto.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modos() {
        assert_eq!(entender(" edge "), (Modo::Apps, "edge".into()));
        assert_eq!(entender(":fuego"), (Modo::Emojis, "fuego".into()));
        assert_eq!(entender("/"), (Modo::Acciones, "".into()));
        assert_eq!(entender("/wal"), (Modo::Acciones, "wal".into()));
        assert_eq!(entender("/wallpaper mar"), (Modo::Fondos, "mar".into()));
        assert_eq!(entender("/clip "), (Modo::Portapapeles, "".into()));
        assert_eq!(entender("/scheme nord").0, Modo::Esquemas);
        assert_eq!(entender("/variant ").0, Modo::Variantes);
        assert_eq!(entender("/shortcuts ").0, Modo::Atajos);
        // Los filtros de antes y lo que tiene su lugar propio
        for t in [
            "/pdf ventas",
            "/games",
            "/settings red",
            "/yt a",
            "/agenda",
            "/mail x",
        ] {
            assert_eq!(entender(t), (Modo::Apps, t.into()));
        }
        let consola = |t: &str| (Modo::Consola, t.to_string());
        assert_eq!(entender(">"), consola(""));
        assert_eq!(entender("> wallpaper"), consola("wallpaper"));
        assert_eq!(entender(">cd /d C:"), consola("cd /d C:"));
    }

    #[test]
    fn nombra_por_palabras() {
        assert!(nombra("Modo oscuro", "osc") && nombra("Modo oscuro", "modo osc"));
        assert!(!nombra("Reproducir", "rpp") && !nombra("Modo oscuro", "scu"));
    }

    #[test]
    fn el_mejor_parecido_gana() {
        let p = |t| puntaje(t, "edge");
        assert!(p("Edge") > p("Microsoft Edge"));
        assert!(p("Microsoft Edge") > p("Knowledge"));
        assert!(p("Knowledge") > p("Excel de gastos"));
        assert_eq!(p("Word"), 0.0);
        assert!(puntaje("Configuración", "configuracion") > 900.0);
        assert_eq!(puntaje("a", "abc"), 0.0);
    }

    #[test]
    fn cuentas() {
        let c = |t| calcular(t).map(numero).unwrap_or_default();
        assert_eq!(c("2+2*3"), "8");
        assert_eq!(c("(2+2) x 3"), "12");
        assert_eq!(c("1,5 ÷ 2"), "0.75");
        assert_eq!(c("100+10%"), "110");
        assert_eq!(c("200-25%"), "150");
        assert_eq!(c("50%*80"), "40");
        assert_eq!(c("10%3"), "1");
        assert_eq!(c("2^3^2"), "512");
        assert_eq!(c("-2^2"), "-4");
        assert_eq!(c("2*-3"), "-6");
        assert_eq!(c("0.1+0.2"), "0.3");
        for no in ["7", "-7", "7+", "1/0", "(1+2", "1..2+1", "7zip", "", "a+b"] {
            assert_eq!(c(no), "", "{no}");
        }
        assert_eq!(calcular(&"(".repeat(90_000)), None);
        assert_eq!(calcular(&format!("{}1+1", "(".repeat(90_000))), None);
    }

    #[test]
    fn filtros() {
        let f = |t| filtro(t);
        assert_eq!(f("ventas"), (None, "ventas".into()));
        assert_eq!(f("/app reap"), (Some(Filtro::Apps), "reap".into()));
        assert_eq!(f("/config red"), (Some(Filtro::Ajustes), "red".into()));
        assert_eq!(f("/games"), (Some(Filtro::Juegos), "".into()));
        assert_eq!(
            f("/yt daft punk"),
            (Some(Filtro::YouTube), "daft punk".into())
        );
        assert_eq!(f("reap /folder"), (Some(Filtro::Carpetas), "reap".into()));
        assert_eq!(
            f("/PDF ventas e:"),
            (
                Some(Filtro::Extensiones(vec!["pdf".into()])),
                "ventas e:".into()
            )
        );
        assert_eq!(
            f("moron /rpp"),
            (
                Some(Filtro::Extensiones(vec!["rpp".into()])),
                "moron".into()
            )
        );
        assert!(
            matches!(f("/xls a").0, Some(Filtro::Extensiones(e)) if e.contains(&"csv".to_string()))
        );
        // Una barra sola o una fecha no son filtros
        assert_eq!(f("/ a").0, None);
        assert_eq!(f("1/2").0, None);
    }
}
