"""Website texts in Spanish (see build-site.py; the keys are those of T["en"])."""

CODE, NAME, LOCALE = "es", "Español", "es_ES"

T = {
    "title": "BigText — editor gratuito para archivos de texto y logs enormes (1–50+ GB)",
    "description": "Abre, busca y edita archivos de texto y logs de 1 GB, 10 GB o 50 GB sin cargarlos en memoria. Una alternativa "
    "gratuita y de código abierto a EmEditor y UltraEdit para Windows, Linux y macOS.",
    "og_title": "BigText — abre archivos de texto de 50 GB sin esperar",
    "skip": "Ir al contenido",
    "nav": ["Funciones", "Rendimiento", "Descarga", "Preguntas"],
    "h1": "Abre archivos de texto de 50 GB sin esperar",
    "sub": "Gratis y de código abierto, para Windows, Linux y macOS. Sin esperar a que el archivo se cargue, sea cual sea su tamaño.",
    "lead": "BigText es un editor para logs, exportaciones CSV, volcados de bases de datos y cualquier archivo demasiado "
    "grande para los editores corrientes, y una alternativa gratuita a EmEditor y UltraEdit. Nunca carga el archivo "
    "entero en memoria: un log de 10 GB se abre en milisegundos y usa unos 100 MB de RAM.",
    "cta": "Descargar gratis",
    "cta2": "Código en GitHub",
    "note": "Windows · Linux · macOS · licencia MIT · escrito en Rust",
    "demo_alt": "BigText abre al instante un log de 50 GB, salta a su final y a su mitad, lo busca con una expresión "
                "regular mientras llegan las coincidencias y sigue un log que crece.",
    "stats": [
        ("24 ms", "hasta dibujar la primera pantalla de un archivo de 50 GB"),
        ("> 4 GB/s", "velocidad de búsqueda de texto"),
        ("108 MB", "de RAM con un archivo de 50 GB abierto"),
        ("< 3 ms", "por fotograma de la interfaz mientras indexa"),
    ],
    "audience_h2": "Para quién",
    "audience": [
        ("DevOps / SRE", "Encuentre la causa de una caída en gigabytes de logs, sin subirlos a ningún sitio."),
        ("DBA", "Extraiga una tabla de un volcado SQL enorme sin restaurar la base de datos."),
        ("Análisis de datos", "Explore un CSV de 40 GB sin importarlo a la memoria."),
        ("SOC / DFIR", "Examine archivos de evidencia en local y comparta solo hallazgos depurados."),
    ],
    "features_h2": "Todo lo que necesitas para archivos gigantes",
    "features_intro": "Hecho para logs, volcados CSV y SQL, exportaciones JSON y cualquier archivo de texto que bloquea a otros editores.",
    "features": [
        ("Abre archivos de cualquier tamaño", "Solo se lee la parte visible: en Windows a través de ventanas mapeadas en memoria, en Linux y macOS en bloques cuando hacen falta. El trabajo en segundo plano procesa el resto, y las unidades de red (en Linux y macOS, los montajes NFS, SMB y sshfs) y, en Windows, las memorias USB se leen por bloques con caché desde un cargador en segundo plano, así que una unidad lenta no bloquea la ventana."),
        ("Ir a una línea al instante", "Un índice de líneas disperso (8 bytes por cada 64 KB) se construye en segundo "
         "plano a 4–5 GB/s. Ir a la línea y la barra de desplazamiento funcionan de inmediato, incluso antes de que "
         "termine la indexación."),
        ("Búsqueda rápida y regex", "Texto simple a más de 4 GB/s y expresiones regulares en tiempo lineal, con opciones de "
         "mayúsculas, palabra completa y varias líneas. «Buscar todo» lista hasta un millón de resultados; F3 funciona "
         "en el acto. Un contador junto al campo de búsqueda muestra cuántas coincidencias tiene el archivo y en cuál estás. El texto encontrado o las líneas con coincidencias se pueden copiar, guardar o abrir en una pestaña nueva."),
        ("Reemplazar en gigabytes", "Reemplaza con $1 y grupos con nombre. Hasta 50.000 cambios son una sola edición que "
         "se puede deshacer; los trabajos mayores se escriben en un archivo nuevo: 22 millones de reemplazos en un "
         "archivo de 10 GB usaron como máximo 63 MB de RAM."),
        ("Edición de verdad", "Escribir, cortar, copiar, pegar, deshacer y rehacer, duplicar o borrar líneas, sangría automática, sobre una piece table, de modo que las ediciones no reescriben el archivo hasta que guardas. Ver → Barra de herramientas añade botones con iconos para los comandos más usados, y los menús contextuales en el texto, en los números de línea y en la tabla ofrecen los comandos para lo que pulsaste."),
        ("Guardado a prueba de fallos", "Al guardar se escribe un archivo temporal, se vuelca al disco y sustituye al "
         "original de forma atómica. Un fallo o un corte de luz nunca deja un archivo a medias. Copias .bak opcionales."),
        ("Codificaciones y vista hex", "UTF-8, UTF-16 LE/BE, Windows-1251, Windows-1252 e ISO-8859-1 se detectan "
         "automáticamente; los finales de línea LF, CRLF y CR se mantienen o se convierten. Los archivos binarios se "
         "abren en una vista hexadecimal. Archivo → Abrir en vista hexadecimal… abre cualquier archivo en ella; se pueden seleccionar bytes y copiarlos en hex."),
        ("Herramientas para logs", "Modo seguimiento (como tail -f) para logs que crecen, resaltado de sintaxis para "
         "logs, JSON, XML, CSV, SQL e INI, marcadores y una vista dividida de un archivo. Los marcadores pueden llevar una nota, y Edición → Marcadores… los lista y los guarda en Markdown."),
        ("Compara archivos enormes", "Una comparación de líneas en streaming de dos archivos de varios gigabytes: 1 GB "
         "contra 1 GB en 0,6 s con unos 2 MB de memoria. Haz clic en una diferencia para ir a ella."),
        ("Filtrar y resaltar", "Muestra solo las líneas que coinciden, o solo las que no, como grep sobre todo el "
         "archivo, y guárdalas en un archivo nuevo. Pinta patrones como ERROR con sus propios colores y mira en la "
         "barra de desplazamiento dónde se agrupan las coincidencias."),
        ("Saltar a una hora", "Escribe 14:32:05 y llega a la primera línea del log con esa hora: una búsqueda binaria "
         "lee unos cientos de kilobytes de un log de 50 GB. Selecciona líneas para ver el tiempo entre ellas."),
        ("Logs comprimidos y tuberías", "Abre archivos .gz y .zst directamente, envía un comando a BigText por una "
         "tubería (journalctl -f | bigtext -) o abre app.log:120 en una línea desde la línea de comandos."),
        ("Tablas CSV", "Los archivos CSV y TSV se abren como una tabla que se desplaza tan rápido como el texto. Ordena por una columna, obtén estadísticas de columna, filtra por una columna y renombra, mueve, exporta o elimina columnas. Un registro con saltos de línea entre comillas es una sola fila. Edita una celda en la propia tabla con Enter o con doble clic y pasa de una celda a otra con las flechas. Una barra sobre la tabla cambia el separador con un clic: coma, punto y coma, tabulador, barra vertical o un carácter propio."),
        ("Herramientas de texto", "Ordena, quita duplicados e invierte líneas, cambia mayúsculas, recorta espacios, "
         "formatea o minimiza JSON y edita muchas líneas a la vez con una selección de columna con Alt+arrastrar."),
        ("A tu manera", "Una paleta de comandos (Ctrl+Mayús+P), atajos que puedes cambiar, cualquier fuente monoespaciada y una interfaz en inglés, ruso, uzbeko, chino simplificado o tradicional, español, portugués, alemán o turco. Las líneas en árabe y hebreo se leen de derecha a izquierda, con las letras árabes unidas."),
        ("Análisis de logs", "Una barra de niveles con filtros ERROR, WARN, INFO y DEBUG y F8 al siguiente error, un "
         "histograma de tiempo, campos del log, patrones de mensajes, valores más frecuentes, huecos de tiempo y las "
         "líneas alrededor de cada coincidencia o con el mismo id de petición. Buscar → Comparar logs (antes / después)… pone lado a lado dos logs, o dos intervalos de tiempo de uno: patrones de mensajes nuevos y desaparecidos, tasas de error y tiempos de respuesta."),
        ("Logs en paralelo por tiempo", "Combina varios logs por marca de tiempo en una vista coloreada, o alinea los "
         "logs abiertos y desplázalos juntos por tiempo, con un desfase de reloj ajustable. El seguimiento sobrevive a "
         "la rotación de logs."),
        ("Casos de investigación", "Archivo → Caso de investigación… reúne las líneas de un incidente de varios logs, en este equipo o en servidores, cada una con una nota, en un archivo .bigtext-case para guardar o entregar; Ctrl+Alt+F2 añade la línea del cursor. El caso guarda dónde está cada línea, su hora y un fragmento corto, nunca los archivos. Comprobar dice qué archivos crecieron, cambiaron o fueron reemplazados, Buscar líneas movidas encuentra las líneas que se movieron, y el caso se guarda como un informe Markdown ordenado por hora. bigtext-cli case hace lo mismo en scripts."),
        ("Cascada de trazas", "Buscar → Cascada de la traza… lista las trazas de una exportación de OpenTelemetry (OTLP JSON), Jaeger o Zipkin, o de líneas de log JSON con id de traza y duraciones, las más lentas primero, y muestra una como cascada: cada span bajo su padre con una barra de cuándo se ejecutó, los errores en rojo. Sin servidor de trazas: una exportación de 400 MB con un millón de spans se lista en menos de un segundo. Un clic lleva a la línea del span, y el log se puede filtrar por la traza. bigtext-cli traces hace lo mismo en scripts."),
        ("JSON y XML", "Un panel de estructura, la ruta JSON del cursor en la barra de estado, plegado, JSON Lines como "
         "tabla, una comprobación estricta que señala el error, conversión entre JSON, JSON Lines y "
         "logfmt y una comparación estructural."),
        ("Tablas que calculan", "Agrupar con sumas, tablas dinámicas, unir dos archivos por una clave, columnas "
         "calculadas, gráficos de columnas, columnas fijas y ocultas, comprobación de filas y exportación a JSON, "
         "Markdown o Excel."),
        ("Compara a tu manera", "Lado a lado o como diff unificado, diferencia siguiente y anterior, ignorar espacios, "
         "mayúsculas o marcas de tiempo, líneas que están en un solo archivo, CSV comparado por clave y parches aplicados. Archivo → Comparar dos textos… compara también dos textos pegados, sin guardarlos antes en archivos."),
        ("Archivos comprimidos y grandes ediciones", "Archivos dentro de zip y tar, archivos .xz y .bz2 mostrados "
         "mientras se descomprimen, guardado directo a .gz o .zst, varios cursores, un editor de columnas y ordenar, "
         "quitar duplicados o ejecutar cualquier comando sobre un archivo de cualquier tamaño."),
        ("Buscar en archivos y scripts", "Busca en una carpeta entera con resultados archivo:línea y usa bigtext-cli "
         "para count, head, tail, slice, replace, herramientas CSV y salida JSON en scripts. Sesiones, modo portátil, y "
         "un segundo arranque abre en la ventana que ya está en marcha."),
        ("Cómodo para todos", "Temas de alto contraste y seguros para daltonismo, escalado de la interfaz, compatibilidad "
         "con lectores de pantalla, modo zen, una regla de columnas sobre el texto, ajuste a una columna con línea guía, una barra de estado clicable, ajustes "
         "recordados para cada archivo y una ventana que se abre donde la cerraste."),
        ("También un editor de código cómodo", "Colores de sintaxis para Python, JavaScript, TypeScript, Java, C#, "
         "C/C++, Go, Rust, PHP, scripts de shell, YAML y más, en One Dark, Monokai, GitHub o Solarized; una barra "
         "lateral de carpeta como en Sublime Text; Ctrl+P para encontrar un archivo, Ctrl+R para las funciones y clases "
         "de un archivo, Ctrl+/ para comentar líneas y corchetes que se cierran solos. Solo se colorean las filas en "
         "pantalla, así que un archivo enorme sigue igual de rápido."),
        ("Logs en servidores", "Abre user@server:/var/log/app.log por SSH con tus claves, un archivo https:// o un objeto s3:// con tus claves de AWS (también MinIO y otros almacenes compatibles con S3), sin descargarlo: solo llega lo que está en pantalla, y por SSH las búsquedas se ejecutan en el servidor. O sigue los últimos megabytes de un log como tail -F."),
        ("Logs de servidores web", "Los logs de acceso de nginx y Apache, los de los balanceadores de carga de AWS y de IIS, y syslog se abren como una tabla con una columna por campo. El informe del log web da en una pasada las URL principales, los errores 5xx por minuto y las solicitudes más lentas: un log de 1 GB en menos de 2 segundos. Un log con un formato propio se abre igual: Archivo → Formatos de log… acepta una expresión regular con un grupo con nombre por columna."),
        ("Logs de contenedores y servicios", "Elige de una lista un contenedor de Docker o Podman, un pod de Kubernetes o un servicio de systemd, en este equipo o en un servidor por SSH, y abre su log: las últimas líneas o minutos, siguiéndolo mientras crece. Se ven los reinicios de un pod, y también se abre su ejecución anterior al último reinicio, donde está el error de la caída."),
        ("Alertas de líneas nuevas", "Dale a un log seguido algunos patrones, como ERROR o una expresión regular: cada línea nueva que coincide se cuenta en la pestaña y se anuncia con una notificación del sistema y un sonido, como mucho una cada diez segundos. En Windows, un clic en la notificación lleva a la línea. Las alertas inteligentes avisan de más de N errores en M minutos, de un patrón de mensaje que el log no había tenido o de una solicitud lenta, y se pueden silenciar."),
        ("Tablas del volcado SQL", "Las tablas de un volcado de mysqldump, pg_dump o SQLite con sus filas y tamaños: un volcado de 1 GB se lista en un segundo aproximadamente. Guarda una tabla en un archivo que se restaura por sí solo, o divide el volcado en un archivo por tabla; en el orden de sus nombres, los archivos restauran toda la base de datos. Las filas de una tabla se pueden ver, abrir como tabla o guardar como CSV o JSON Lines."),
        ("Parquet y Arrow", "Un archivo .parquet o un archivo Arrow IPC (Feather v2) se abre como una tabla de solo lectura con sus filas, sin Python. Archivo → Información del archivo Parquet / Arrow… muestra las columnas con sus tipos, nulos y mín. / máx. del pie del archivo, los grupos de filas y los metadatos; las columnas marcadas se abren por separado, o el archivo entero como JSON Lines. Solo se leen las columnas pedidas, un grupo de filas a la vez, así que 10 millones de filas ocupan unos 33 MB de memoria. bigtext-cli parquet hace lo mismo en scripts."),
        ("Compartir de forma segura", "Archivo → Compartir de forma segura… oculta tokens (claves de GitHub, AWS, Slack, Stripe y Google aunque no lleven un nombre delante), contraseñas, claves de API, cookies, secretos en URL y direcciones de correo (y, si lo pides, direcciones IP o tus propios patrones) en una selección o en todo el archivo antes de pegarlo en una issue. Cada valor se convierte en una etiqueta como <email-3f9a2c>, y una vista previa muestra exactamente lo que se escribirá. Las reglas encuentran los secretos comunes, no todos, así que revisa antes de compartir. bigtext-cli redact hace lo mismo en scripts."),
        ("Una consulta para cualquier log", "Cambia la barra de búsqueda a {} y la vista de filtro deja solo las líneas que cumplen una consulta, como .status >= 500 and .method = POST en un log de nginx. Las consultas por campo leen JSON Lines, logfmt y las columnas de los logs de servidores web y syslog, con or, not, paréntesis, in (a, b) y horas como .time >= 10:00. bigtext-cli query hace lo mismo en scripts."),
        ("Pregunta a BigText (IA opcional)", "Pulsa Ctrl+K y pregunta con tus palabras, como «encuentra todos los errores» o «¿cuándo empezaron los timeouts?». La IA nunca lee el archivo: convierte la petición en pasos propios de BigText (el filtro por niveles, «Buscar todo» con una expresión regular que ella escribe, consultas por campos, el histograma de tiempo, condiciones de tabla), que se ejecutan en tu equipo, y solo recibe recuentos y unas pocas líneas, así que un archivo de 50 GB cuesta tan poco como uno pequeño. Las respuestas enlazan a sus líneas, y un cambio en el archivo espera a que pulses «Aplicar». El botón AI de la barra de búsqueda escribe un patrón a partir de una descripción o de líneas de ejemplo. Desactivado hasta que eliges un proveedor: una API en la nube (Anthropic, OpenAI, Gemini, Mistral, DeepSeek, OpenRouter y otros) o un modelo en tu propio equipo con Ollama, LM Studio o llama.cpp. bigtext-cli ask hace lo mismo en scripts."),
    ],
    "gallery_h2": "Capturas",
    "gallery": {
        "search": "«Buscar todo» con regex en un log de 10 GB: 166 coincidencias en 4 s (2,5 GB/s).",
        "compare": "Comparando dos logs de 48 MB: diferencias encontradas en 0,04 s; haz clic en una para ir a ella.",
        "hex": "Vista hexadecimal en mitad de un archivo de 10 GB, en el desplazamiento 0x140000000.",
        "json": "Tema claro con resaltado de JSON, una vista dividida y marcadores.",
    },
    "how_h2": "Cómo BigText se mantiene rápido",
    "how_intro": "Los editores corrientes leen el archivo entero antes de mostrar nada. BigText lee solo lo que hay en "
    "pantalla y hace todo lo demás en hilos en segundo plano, así que la ventana responde en menos de 3 ms.",
    "how": [
        ("Ventanas mapeadas en memoria", "El archivo se mapea en ventanas de 256 MB y solo se tocan los bytes que miras. La búsqueda, la indexación y el guardado usan lecturas en streaming aparte. En Linux y macOS la pantalla lee bloques de 64 KB, así que un archivo recortado mientras está abierto no puede cerrar el programa."),
        ("Índice de líneas disperso", "Un punto de control de 8 bytes por cada 64 KB: 8 MB de índice para un archivo de "
         "50 GB. Las posiciones de línea entre puntos de control se cuentan bajo demanda con SIMD."),
        ("Piece table", "Las ediciones se guardan como pequeñas piezas sobre el archivo original, así que insertar una "
         "línea en un archivo de 50 GB cuesta unos pocos bytes y deshacer es instantáneo."),
        ("Guardado atómico", "Un archivo temporal junto al original, fsync y después un reemplazo atómico (ReplaceFileW "
         "en Windows conserva atributos y permisos)."),
    ],
    "perf_h2": "Rendimiento medido",
    "perf_intro": "Resultados de las pruebas de rendimiento integradas de BigText 0.14.0 con archivos de prueba de 1 GB, "
    "10 GB y 50 GB en Windows 11, con los archivos en la caché del sistema. El método y los informes completos están en BENCHMARKS.md.",
    "perf_cols": ("Tarea", "Resultado"),
    "perf": [
        ("Abrir → primera pantalla de texto (1–50 GB)", "se dibuja en 22–26 ms, en pantalla en unos 0,1 s"),
        ("Saltar a una línea en un archivo de 50 GB", "menos de 2 ms"),
        ("Construir el índice de líneas", "4,4–5,3 GB/s (50 GB en unos 10 s)"),
        ("Búsqueda de texto simple", "4,4–5,0 GB/s"),
        ("Búsqueda con regex", "4,0–4,6 GB/s con parte literal"),
        ("Reemplazar todo en un archivo de 10 GB", "47–63 MB de memoria máxima; el tiempo depende del disco"),
        ("Memoria con un archivo de 50 GB abierto", "108 MB"),
        ("Arranque → primer fotograma", "139–157 ms"),
    ],
    "dl_h2": "Descargar BigText",
    "dl_intro": "Gratis para uso personal y comercial. Sin cuenta, sin telemetría, un solo ejecutable.",
    "dl": [
        ("Windows 10 / 11", "Instalador con «Abrir con» y menú contextual del Explorador, o una versión portátil. Los "
         "programas no están firmados: si SmartScreen pregunta, elige «Más información» → «Ejecutar de todas formas».",
         [("Instalador (.exe)", "bigtext-setup-windows-x64.exe"), ("Portátil (.zip)", "bigtext-windows-x64.zip")]),
        ("Linux x64", "Un AppImage que funciona en la mayoría de distribuciones, un paquete .deb para Debian y Ubuntu, "
         "un paquete .rpm para Fedora, RHEL 10 y openSUSE Tumbleweed o un .tar.gz portátil.",
         [("AppImage", "bigtext-linux-x64.AppImage"), (".deb", "bigtext-linux-x64.deb"), (".rpm", "bigtext-linux-x64.rpm"), (".tar.gz", "bigtext-linux-x64.tar.gz")]),
        ("macOS", "BigText.app para Apple Silicon e Intel. La app no está notarizada por Apple: la primera vez, abre "
         "Ajustes del Sistema → Privacidad y seguridad y pulsa «Abrir igualmente» (o ejecuta xattr -dr com.apple.quarantine /Applications/BigText.app).",
         [("Apple Silicon", "bigtext-macos-arm64.app.zip"), ("Intel", "bigtext-macos-x64.app.zip")]),
    ],
    "dl_all": "Todas las versiones y sus notas",
    "dl_pm": "Instalar con un gestor de paquetes",
    "dl_pm_scoop": "Windows, con Scoop:",
    "dl_pm_brew": "macOS y Linux, con Homebrew: la versión de línea de comandos, o la app con --cask:",
    "dl_pm_aur": "Arch Linux, desde el AUR con yay u otro asistente de AUR:",
    "dl_source": "Instalar con Cargo",
    "dl_source_text": "Instala Rust desde rustup.rs y ejecuta:",
    "dl_source_text2": "O compílalo desde el código fuente:",
    "faq_h2": "Preguntas frecuentes",
    "faq": [
        ("¿Cómo abro un archivo de texto de 50 GB?",
         "Instala BigText y abre el archivo con Archivo → Abrir, arrastrándolo a la ventana o con clic derecho → «Open "
         "with BigText». La primera pantalla se dibuja en unos 25 ms, sea cual sea el tamaño, y se ve en unos 0,1 s (con el archivo en la caché del sistema); el desplazamiento e ir a la "
         "línea funcionan mientras el índice de líneas se construye en segundo plano."),
        ("¿Es BigText una alternativa a EmEditor o UltraEdit?",
         "Para archivos grandes, sí. Como ellos, BigText abre archivos de varios gigabytes sin cargarlos en memoria y "
         "los busca, edita y guarda; a diferencia de ellos, es gratuito y de código abierto. "
         "No tiene macros ni plugins: su esfuerzo va a los archivos enormes, los logs y las tablas."),
        ("¿BigText carga el archivo entero en memoria?",
         "No. Lee solo la parte que está en pantalla y procesa todo lo demás en segundo plano. Con un archivo de 50 GB "
         "abierto usa unos 108 MB de RAM, la mayor parte para la propia interfaz."),
        ("¿Puedo editar y guardar archivos muy grandes?",
         "Sí. Las ediciones se guardan en una piece table sobre el archivo original, así que escribir es instantáneo en "
         "cualquier tamaño. Al guardar, el resultado se escribe en un archivo temporal que sustituye al original de forma "
         "atómica, de modo que el original nunca se daña si algo sale mal."),
        ("¿Qué tan rápida es la búsqueda en archivos enormes?",
         "El texto simple se busca a 4,4–5,0 GB/s y las expresiones regulares habituales a 4,0–4,6 GB/s, así que un log "
         "de 10 GB tarda 2–3 segundos. F3 encuentra la siguiente coincidencia al instante, sin esperar a una búsqueda "
         "completa."),
        ("¿Puede seguir un log que crece, como tail -f?",
         "Sí. Ver → Seguir mantiene la vista al final del archivo e indexa las líneas nuevas a medida que llegan. BigText "
         "también nota cuando un archivo cambia en el disco y ofrece recargarlo."),
        ("¿Puede abrir un archivo que es una sola línea enorme, como un JSON minimizado?",
         "Sí. Las líneas de más de 64 KB se muestran partidas en filas, así que incluso una sola línea de 2 GB se "
         "desplaza con fluidez."),
        ("¿Qué codificaciones y finales de línea admite?",
         "UTF-8, UTF-16 LE/BE (con o sin BOM), Windows-1251, Windows-1252 e ISO-8859-1, detectadas automáticamente y "
         "cambiables con Archivo → Reabrir con codificación. Los finales LF, CRLF, CR y mezclados se detectan y pueden "
         "convertirse al guardar."),
        ("¿BigText es gratis y en qué sistemas funciona?",
         "BigText es gratuito y de código abierto con licencia MIT. Windows 10 y 11 es la plataforma principal, probada "
         "a fondo; las versiones para Linux y macOS (Apple Silicon e Intel) se compilan y prueban en CI con cada cambio."),
    ],
    "privacy": "Privacidad",
    "privacy_items": [
        "Búsqueda de actualizaciones: solo cuando la pides (Ayuda → Buscar actualizaciones…), o una vez al día si "
        "aceptaste las comprobaciones automáticas la primera vez que se inició BigText. La petición va a la API de "
        "GitHub y lleva la versión de BigText; nada sobre ti ni tus archivos.",
        "Archivos remotos: BigText se conecta solo al servidor o la dirección que escribes.",
        "Asistente de IA: desactivado, y no envía nada, hasta que eliges un proveedor (IA → Ajustes de IA…). Entonces una petición va a ese proveedor con un perfil breve del archivo abierto y los resultados breves de los pasos que BigText ejecuta en tu equipo, nunca el archivo entero. Las líneas para un proveedor en la nube pasan antes por la ocultación de «Compartir de forma segura», una pregunta envía como mucho 16 KB de texto del archivo y BigText muestra lo que va a enviar antes de la primera petición. Con un modelo en tu propio equipo nada sale de él. Las claves se guardan en el llavero del sistema, no en los ajustes.",
        "Sin telemetría, estadísticas de uso ni informes de fallos.",
    ],
    "made_by": "Hecho por",
    "license": "licencia MIT",
    "lang_label": "Idioma",
    "nf_title": "Página no encontrada",
    "nf_text": "Esta página no existe.",
    "nf_home": "Ir a la página principal de BigText",
}

LABELS = {
    "guides_h2": "Guías",
    "guides_intro": "Paso a paso, para los archivos por los que más se pregunta.",
    "steps": "Paso a paso",
    "tips": "Conviene saber",
    "cta": "Descargar BigText gratis",
    "more": "Más guías",
    "home": "Inicio de BigText",
}

GUIDES = [
    {
        "slug": "open-csv-larger-than-excel",
        "title": "Abrir un CSV de más de 1.048.576 filas (el límite de Excel) — BigText",
        "description": "Excel se detiene en 1.048.576 filas. Abre el CSV completo, de cualquier tamaño, como tabla en "
                       "BigText, gratis: ordénalo, fíltralo, agrúpalo o divídelo en partes que Excel pueda cargar.",
        "h1": "Abrir un archivo CSV con más filas que las 1.048.576 de Excel",
        "card": "Excel se detiene en 1.048.576 filas. Abre el archivo entero como tabla, analízalo o divídelo para Excel.",
        "intro": [
            "La cuadrícula de Excel termina en la fila 1.048.576. Con un CSV mayor avisa de que los datos son demasiado "
            "grandes, y las filas que pasan del límite se pierden si guardas. Las exportaciones de logs, pedidos o "
            "tablas de bases de datos suelen ser mayores.",
            "BigText abre un CSV de cualquier tamaño como tabla al instante y nunca lo carga en memoria: un archivo de 50 "
            "millones de filas se desplaza tan rápido como uno de cincuenta. Es gratuito y funciona en Windows, Linux y macOS.",
        ],
        "steps": [
            ("Abre el archivo", "Descarga BigText y abre el .csv o .tsv con Archivo → Abrir, o arrástralo a la ventana. "
             "Se abre como tabla: el separador (coma, punto y coma, tabulador o barra vertical) se detecta en las "
             "primeras líneas y la primera fila queda como encabezado fijo. {{Ctrl+T}} cambia entre tabla y texto."),
            ("Muévete por el archivo", "Desplázate, pulsa {{Ctrl+G}} para ir a una fila o {{Ctrl+F}} para buscar en todo "
             "el archivo; «Buscar todo» lista cada coincidencia con su línea. Nada espera a que el archivo cargue, porque "
             "nunca se carga."),
            ("Analízalo sin Excel", "Haz clic derecho en un encabezado de columna: «Estadísticas…» (filas, valores vacíos "
             "y distintos, suma, media, mínimo, máximo y los valores más frecuentes), filtrar filas por esa columna, "
             "«Agrupar filas por esta columna…» con sumas de otra columna y «Tabla dinámica por esta columna…». Ordenar "
             "funciona en archivos de hasta 1 GB."),
            ("O ajústalo a Excel", "Archivo → Dividir archivo… corta el CSV en {{name.part001.csv}}, {{name.part002.csv}}… con un número de líneas dado, por ejemplo 1.000.000, siempre entre registros (un campo entre comillas con saltos de línea queda entero), y «Repetir la fila de encabezado en cada parte» pone los nombres de columna al principio de cada una. Para quedarte solo con algunas filas, fíltralas («Filtrar filas por condiciones…») y guarda el resultado como un CSV nuevo y más pequeño."),
        ],
        "tips": [
            "Ver → Comprobar filas de la tabla… lista los registros con un número de campos incorrecto, una comilla "
            "suelta o texto en una columna numérica, con sus números de línea.",
            "Las mismas herramientas funcionan en scripts con {{bigtext-cli}}, por ejemplo {{bigtext-cli pivot}}.",
        ],
    },
    {
        "slug": "open-large-log-file",
        "title": "Abrir un log de 10 GB sin que se congele — BigText",
        "description": "Abre al instante un log de cualquier tamaño y búscalo, fíltralo y síguelo sin que el editor se "
                       "congele: saltar a una hora, filtrar por nivel, un filtro como grep, tail -F. Gratis, para "
                       "Windows, Linux y macOS.",
        "h1": "Abrir un archivo de log de 10 GB sin que se congele",
        "card": "Ábrelo al instante, salta a una hora, filtra por nivel, quédate con lo importante y síguelo en vivo.",
        "intro": [
            "Notepad++ avisa de que un archivo de más de 2 GB puede tardar minutos en abrirse, VS Code mantiene el "
            "archivo entero en memoria, y ambos pueden congelarse con un log grande. BigText lee solo lo que hay en "
            "pantalla, así que un log de 10 o 50 GB se abre al instante y usa unos 100 MB de memoria.",
        ],
        "steps": [
            ("Ábrelo", "Usa Archivo → Abrir, arrastra el archivo a la ventana o ejecuta {{bigtext app.log}} en una "
             "terminal ({{bigtext app.log:120}} lo abre en la línea 120). Los logs en .gz y .zst se abren directamente."),
            ("Muévete por él", "{{Ctrl+Fin}} va a la última línea al instante. Ir a la línea ({{Ctrl+G}}) funciona antes "
             "de que termine el índice de líneas; hasta entonces los números de línea llevan {{~}}. Ir a la hora "
             "({{Ctrl+Mayús+T}}) acepta {{14:32:05}} y te lleva a la primera línea con esa hora."),
            ("Encuentra los errores", "La barra de niveles sobre un log filtra las líneas ERROR, WARN, INFO y DEBUG, y "
             "{{F8}} salta al siguiente error. {{Ctrl+F}} busca en todo el archivo, con expresiones regulares si quieres, "
             "y «Buscar todo» lista las coincidencias."),
            ("Quédate con lo importante", "La vista de filtro muestra solo las líneas que coinciden, o solo las que no, "
             "como grep sobre todo el archivo, y las guarda en un archivo nuevo."),
            ("Síguelo en vivo", "El modo seguimiento ({{bigtext -f app.log}}, o «Seguir los cambios del archivo (tail)» en "
             "la paleta de comandos) añade las líneas nuevas como {{tail -F}} y sobrevive a la rotación de logs. Un log en "
             "un servidor se abre por SSH con tus claves: {{bigtext -f user@server:/var/log/syslog}}."),
        ],
        "tips": [
            "Se pueden combinar varios logs por tiempo en una sola vista, o desplazar dos logs juntos por tiempo.",
            "La búsqueda, el filtro y el guardado van en segundo plano con barra de progreso y Cancelar, así que la "
            "ventana sigue respondiendo.",
            "Con {} en la barra de búsqueda, el filtro acepta una consulta por campo en vez de texto: {{.status >= 500 and .method = POST}} en un log de nginx, {{.level == \"error\" and .duration > 500}} en JSON Lines.",
            "Antes de pegar líneas de un log en una issue, Archivo → Compartir de forma segura… oculta sus tokens, contraseñas y direcciones de correo.",
        ],
    },
    {
        "slug": "extract-table-from-mysqldump",
        "title": "Extraer una tabla de un archivo mysqldump — BigText",
        "description": "Lista las tablas de un volcado SQL de varios gigabytes y guarda la que necesitas en un "
                       "archivo que se restaura por sí solo, sin cargar el volcado en memoria. Gratis, para "
                       "Windows, Linux y macOS.",
        "h1": "Extraer una tabla de un archivo mysqldump",
        "card": "Lista las tablas de un volcado SQL enorme y guarda la que necesitas en un archivo que se restaura "
                "por sí solo.",
        "intro": [
            "Un mysqldump completo de una base de datos puede ocupar decenas de gigabytes, y a menudo solo "
            "necesitas una tabla: para restaurarla, revisar sus datos o enviársela a alguien. BigText abre el "
            "volcado al instante sin cargarlo en memoria, lista sus tablas en una sola pasada y escribe la que "
            "necesitas en su propio archivo, con lo que hace falta para restaurarla.",
        ],
        "steps": [
            ("Abre el volcado", "Abre el archivo .sql con Archivo → Abrir o arrastrándolo a la ventana. Un volcado "
             ".sql.gz también se abre directamente."),
            ("Lista las tablas", "«Archivo → Tablas del volcado SQL…» lee el volcado una vez, a cerca de un "
             "gigabyte por segundo, y lista sus tablas con sus filas y tamaños, en el orden del volcado o las "
             "mayores primero. Para encontrar una tabla entre cientos, escribe parte del nombre en el filtro."),
            ("Revisa la tabla", "Haz clic en una tabla para ir a su CREATE TABLE y ver sus columnas."),
            ("Guárdala en un archivo", "Haz clic derecho en la tabla y elige «Guardar esta tabla como…». El "
             "archivo recibe las sentencias DROP y CREATE de la tabla, sus filas, claves, índices y disparadores, "
             "y la configuración del principio y del final del volcado, así que se restaura por sí solo: {{mysql "
             "shop < orders.sql}}."),
        ],
        "tips": [
            "Varias tablas: márcalas en la lista y pulsa «Guardar las tablas marcadas en un archivo…». «Abrir esta "
            "tabla en una pestaña nueva» muestra una tabla sin guardarla.",
            "«Dividir en un archivo por tabla…» escribe un archivo por tabla, uno para lo que va antes de las "
            "tablas y otro para las vistas, rutinas y claves foráneas que van después. En el orden de sus nombres "
            "restauran todo el volcado: {{for f in shop.*.sql; do mysql shop < \"$f\"; done}}.",
            "Los volcados de pg_dump en formato de texto y los archivos {{.dump}} de SQLite funcionan igual. En "
            "scripts: {{bigtext-cli sqldump shop.sql extract orders -o orders.sql}}.",
            "Para ver los datos de una tabla, haz clic derecho en ella y elige «Mostrar sus filas». «Guardar sus filas como CSV…» (o como JSON Lines…) escribe solo las filas, con los nombres de las columnas, para una hoja de cálculo o un script: {{bigtext-cli sqldump shop.sql rows orders -o orders.csv}}.",
        ],
    },
]
