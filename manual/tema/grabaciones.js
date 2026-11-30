// Reproduce las grabaciones de los casos de uso (<div class="grabacion" data-cast="…">).
// Las pausas largas se acortan a 2 s, como con `asciinema play`, y los marcadores de
// cada paso aparecen en la barra de progreso.
(function () {
    "use strict";
    function crear() {
        if (typeof AsciinemaPlayer === "undefined") {
            return;
        }
        document.querySelectorAll(".grabacion[data-cast]").forEach(function (div) {
            AsciinemaPlayer.create(div.dataset.cast, div, {
                fit: "width",
                idleTimeLimit: 2,
                poster: "npt:0:3",
                terminalFontFamily: "'DejaVu Sans Mono', 'Source Code Pro', monospace",
            });
        });
    }
    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", crear);
    } else {
        crear();
    }
})();
