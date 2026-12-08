/* Clerse main menu, ported one to one from the GPUI app (crates/clerse-ui/src/views/menu/*.rs,
   menu_fixtures.rs, menu_live.rs). Exposes window.ClerseMenu = { open(screen), close() }.
   Plain data arrays + small render functions that return HTML strings; no dependencies. */
(function () {
  var WORD = "<svg viewBox=\"0 0 1000 3021\" aria-hidden=\"true\"><path fill=\"currentColor\" d=\"M188 302Q188 222 222.5 163.0Q257 104 320.0 71.5Q383 39 467 39Q551 39 614.0 71.5Q677 104 711.5 163.0Q746 222 746 302Q746 404 693.0 471.5Q640 539 545 551L538 419Q589 411 615.5 379.5Q642 348 642 302Q642 240 596.0 206.0Q550 172 467 172Q384 172 338.0 206.0Q292 240 292 302Q292 349 319.0 380.5Q346 412 403 419L397 551Q301 540 244.5 472.5Q188 405 188 302ZM200 778Q200 719 230.0 684.5Q260 650 326 650H910V778H339Q299 778 299 818V857H200ZM188 1178Q188 1098 222.5 1039.0Q257 980 320.0 948.0Q383 916 467 916Q551 916 614.0 948.0Q677 980 711.5 1038.5Q746 1097 746 1175Q746 1251 712.0 1308.0Q678 1365 614.0 1396.5Q550 1428 460 1428H431V1049Q361 1052 325.5 1087.0Q290 1122 290 1179Q290 1266 364 1290L356 1421Q278 1399 233.0 1334.5Q188 1270 188 1178ZM517 1049V1296Q582 1291 613.5 1258.5Q645 1226 645 1175Q645 1123 612.0 1090.0Q579 1057 517 1049ZM200 1538H734V1658L630 1661Q684 1677 709.0 1708.0Q734 1739 734 1789V1838H624V1788Q624 1727 596.5 1696.5Q569 1666 508 1666H200ZM188 2164Q188 2042 239.0 1982.0Q290 1922 368 1916L374 2047Q332 2054 309.0 2080.5Q286 2107 286 2165Q286 2210 300.5 2233.5Q315 2257 346 2257Q364 2257 376.0 2248.5Q388 2240 397.0 2215.5Q406 2191 415 2144Q429 2063 449.5 2017.0Q470 1971 501.0 1952.5Q532 1934 578 1934Q652 1934 699.0 1991.5Q746 2049 746 2160Q746 2237 721.5 2286.5Q697 2336 656.5 2361.5Q616 2387 566 2391L560 2261Q598 2259 623.0 2235.0Q648 2211 648 2158Q648 2113 630.0 2089.5Q612 2066 582 2066Q550 2066 534.5 2088.5Q519 2111 509 2171Q497 2253 476.0 2301.0Q455 2349 423.5 2369.5Q392 2390 348 2390Q271 2390 229.5 2328.5Q188 2267 188 2164ZM188 2731Q188 2651 222.5 2592.0Q257 2533 320.0 2501.0Q383 2469 467 2469Q551 2469 614.0 2501.0Q677 2533 711.5 2591.5Q746 2650 746 2728Q746 2804 712.0 2861.0Q678 2918 614.0 2949.5Q550 2981 460 2981H431V2602Q361 2605 325.5 2640.0Q290 2675 290 2732Q290 2819 364 2843L356 2974Q278 2952 233.0 2887.5Q188 2823 188 2731ZM517 2602V2849Q582 2844 613.5 2811.5Q645 2779 645 2728Q645 2676 612.0 2643.0Q579 2610 517 2602Z\"/></svg>";
  'use strict';

  /* ---------- icons (inline SVG) ---------- */
  var ICONS = {
  // stroke width, inner svg (Lucide, ISC; copied from crates/clerse-theme/assets/icons)
  "app-window": ['2.5', "<rect x='2' y='4' width='20' height='16' rx='4' /> <path d='M2 9h20' />"],
  "archive": ['2.5', "<rect width='20' height='5' x='2' y='3' rx='1' /> <path d='M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8' /> <path d='M10 12h4' />"],
  "arrow-up-bold": ['4.2', "<path d='M12 19.5V6.5M5.2 12.2 12 5l6.8 7.2' />"],
  "arrow-up": ['2.5', "<path d='m5 12 7-7 7 7' /> <path d='M12 19V5' />"],
  "book-open": ['2.5', "<path d='M12 7v14' /> <path d='M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z' />"],
  "check": ['2.5', "<path d='M20 6 9 17l-5-5' />"],
  "chevron-down": ['2.5', "<path d='m6 9 6 6 6-6' />"],
  "chevron-right": ['2.5', "<path d='m9 18 6-6-6-6' />"],
  "circle-alert": ['2.5', "<circle cx='12' cy='12' r='10' /> <line x1='12' x2='12' y1='8' y2='12' /> <line x1='12' x2='12.01' y1='16' y2='16' />"],
  "circle-play": ['2.5', "<circle cx='12' cy='12' r='10' /> <polygon points='10 8 16 12 10 16 10 8' />"],
  "clock": ['2.5', "<circle cx='12' cy='12' r='10' /> <polyline points='12 6 12 12 16 14' />"],
  "columns-3": ['2.5', "<rect width='18' height='18' x='3' y='3' rx='2' /> <path d='M9 3v18' /> <path d='M15 3v18' />"],
  "copy": ['2', "<rect width='14' height='14' x='8' y='8' rx='2' ry='2' /> <path d='M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2' />"],
  "corner-down-left": ['2.5', "<polyline points='9 10 4 15 9 20' /> <path d='M20 4v7a4 4 0 0 1-4 4H4' />"],
  "crosshair": ['2.5', "<circle cx='12' cy='12' r='10' /> <line x1='22' x2='18' y1='12' y2='12' /> <line x1='6' x2='2' y1='12' y2='12' /> <line x1='12' x2='12' y1='6' y2='2' /> <line x1='12' x2='12' y1='22' y2='18' />"],
  "diff": ['2.5', "<path d='M12 3v14' /> <path d='M5 10h14' /> <path d='M5 21h14' />"],
  "file-diff": ['2.5', "<path d='M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z' /> <path d='M9 10h6' /> <path d='M12 13V7' /> <path d='M9 17h6' />"],
  "file-lines": ['2.5', "<path d='M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z' /> <path d='M9 14h6' /> <path d='M9 18h4' />"],
  "file-text": ['2.5', "<path d='M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z' /> <path d='M14 2v4a2 2 0 0 0 2 2h4' /> <path d='M10 9H8' /> <path d='M16 13H8' /> <path d='M16 17H8' />"],
  "file": ['2.5', "<path d='M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z' /> <path d='M14 2v4a2 2 0 0 0 2 2h4' />"],
  "flow": ['2.5', "<rect width='7' height='7' x='3' y='3' rx='1.5' /> <path d='M6.5 10v4.5a2 2 0 0 0 2 2H14' /> <rect width='7' height='7' x='14' y='13' rx='1.5' />"],
  "focus": ['2.5', "<circle cx='12' cy='12' r='3' /> <path d='M3 7V5a2 2 0 0 1 2-2h2' /> <path d='M17 3h2a2 2 0 0 1 2 2v2' /> <path d='M21 17v2a2 2 0 0 1-2 2h-2' /> <path d='M7 21H5a2 2 0 0 1-2-2v-2' />"],
  "folder-closed": ['2.5', "<path d='M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z' /> <path d='M2 10h20' />"],
  "folder-open": ['2.5', "<path d='m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2' />"],
  "folder-tree": ['2.5', "<path d='M20 10a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1h-2.5a1 1 0 0 1-.8-.4l-.9-1.2A1 1 0 0 0 15 3h-2a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1Z' /> <path d='M20 21a1 1 0 0 0 1-1v-3a1 1 0 0 0-1-1h-2.9a1 1 0 0 1-.88-.55l-.42-.85a1 1 0 0 0-.92-.6H13a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1Z' /> <path d='M3 5a2 2 0 0 0 2 2h3' /> <path d='M3 3v13a2 2 0 0 0 2 2h3' />"],
  "folder": ['2.5', "<path d='M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z' />"],
  "funnel": ['2.5', "<path d='M10 20a1 1 0 0 0 .553.895l2 1A1 1 0 0 0 14 21v-7a2 2 0 0 1 .517-1.341L21.74 4.67A1 1 0 0 0 21 3H3a1 1 0 0 0-.742 1.67l7.225 7.989A2 2 0 0 1 10 14z' />"],
  "git-branch-3": ['2.5', "<line x1='6' x2='6' y1='9' y2='15' /> <circle cx='6' cy='6' r='3' /> <circle cx='18' cy='6' r='3' /> <circle cx='6' cy='18' r='3' /> <path d='M18 9a9 9 0 0 1-9 9' />"],
  "git-branch": ['2.5', "<line x1='6' x2='6' y1='3' y2='15' /> <circle cx='18' cy='6' r='3' /> <circle cx='6' cy='18' r='3' /> <path d='M18 9a9 9 0 0 1-9 9' />"],
  "grid-2x2": ['2.5', "<path d='M12 3v18' /> <path d='M3 12h18' /> <rect x='3' y='3' width='18' height='18' rx='2' />"],
  "house": ['2.5', "<path d='M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8' /> <path d='M3 10a2 2 0 0 1 .709-1.528l7-5.999a2 2 0 0 1 2.582 0l7 5.999A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z' />"],
  "image": ['2.5', "<rect width='18' height='18' x='3' y='3' rx='2' ry='2' /> <circle cx='9' cy='9' r='2' /> <path d='m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21' />"],
  "inbox": ['2.5', "<polyline points='22 12 16 12 14 15 10 15 8 12 2 12' /> <path d='M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z' />"],
  "info": ['2.5', "<circle cx='12' cy='12' r='10' /> <path d='M12 16v-4' /> <path d='M12 8h.01' />"],
  "layout-grid": ['2.5', "<rect width='7' height='7' x='3' y='3' rx='1' /> <rect width='7' height='7' x='14' y='3' rx='1' /> <rect width='7' height='7' x='14' y='14' rx='1' /> <rect width='7' height='7' x='3' y='14' rx='1' />"],
  "layout-panel-top": ['2.5', "<rect width='18' height='7' x='3' y='3' rx='1' /> <rect width='7' height='7' x='3' y='14' rx='1' /> <rect width='7' height='7' x='14' y='14' rx='1' />"],
  "list-tree": ['2.5', "<path d='M21 12h-8' /> <path d='M21 6H8' /> <path d='M21 18h-8' /> <path d='M3 6v4c0 1.1.9 2 2 2h3' /> <path d='M3 10v6c0 1.1.9 2 2 2h3' />"],
  "list": ['2.5', "<path d='M3 12h.01' /> <path d='M3 18h.01' /> <path d='M3 6h.01' /> <path d='M8 12h13' /> <path d='M8 18h13' /> <path d='M8 6h13' />"],
  "loader-circle": ['2', "<path d='M21 12a9 9 0 1 1-6.219-8.56' />"],
  "maximize-2": ['2.5', "<polyline points='15 3 21 3 21 9' /> <polyline points='9 21 3 21 3 15' /> <line x1='21' x2='14' y1='3' y2='10' /> <line x1='3' x2='10' y1='21' y2='14' />"],
  "message-square": ['2.5', "<path d='M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z' />"],
  "minus": ['2.5', "<path d='M5 12h14' />"],
  "note": ['2.5', "<path d='M21 15V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10Z' /> <path d='M15 21v-4a2 2 0 0 1 2-2h4' />"],
  "panel-top": ['2.5', "<rect width='18' height='18' x='3' y='3' rx='2' /> <path d='M3 9h18' />"],
  "plus": ['2.5', "<path d='M5 12h14' /> <path d='M12 5v14' />"],
  "refresh-cw": ['2.5', "<path d='M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8' /> <path d='M21 3v5h-5' /> <path d='M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16' /> <path d='M8 16H3v5' />"],
  "rotate-cw": ['2.5', "<path d='M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8' /> <path d='M21 3v5h-5' />"],
  "search": ['2.5', "<circle cx='11' cy='11' r='8' /> <path d='m21 21-4.3-4.3' />"],
  "server": ['2.5', "<rect width='20' height='8' x='2' y='2' rx='2' ry='2' /> <rect width='20' height='8' x='2' y='14' rx='2' ry='2' /> <line x1='6' x2='6.01' y1='6' y2='6' /> <line x1='6' x2='6.01' y1='18' y2='18' />"],
  "settings": ['2.5', "<path d='M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z' /> <circle cx='12' cy='12' r='3' />"],
  "square-terminal": ['2.5', "<path d='m7 11 2-2-2-2' /> <path d='M11 13h4' /> <rect width='18' height='18' x='3' y='3' rx='2' ry='2' />"],
  "star": ['2.5', "<path d='M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z' />"],
  "sticky-note": ['2.5', "<path d='M16 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V8Z' /> <path d='M15 3v4a2 2 0 0 0 2 2h4' />"],
  "sun": ['2.5', "<path d='M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z' /> <circle cx='12' cy='12' r='3' />"],
  "terminal-wide": ['2.5', "<rect width='20' height='16' x='2' y='4' rx='3' /> <path d='m6.5 9 3 3-3 3' /> <path d='M12 15h5' />"],
  "trash-2": ['2.5', "<path d='M3 6h18' /> <path d='M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6' /> <path d='M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2' /> <line x1='10' x2='10' y1='11' y2='17' /> <line x1='14' x2='14' y1='11' y2='17' />"],
  "trash": ['2.5', "<path d='M3 6h18' /> <path d='M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6' /> <path d='M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2' />"],
  "tray": ['2.5', "<path d='M22 12h-6l-2 3h-4l-2-3H2' /> <path d='M2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6' /> <path d='M2 12 5.5 5' /> <path d='M22 12 18.5 5' />"],
  "workflow": ['2.5', "<rect width='8' height='8' x='3' y='3' rx='2' /> <path d='M7 11v4a2 2 0 0 0 2 2h4' /> <rect width='8' height='8' x='13' y='13' rx='2' />"],
  "wrench": ['2', "<path d='M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z' />"],
  "x": ['2.5', "<path d='M18 6 6 18' /> <path d='m6 6 12 12' />"]
  };
  var MARK = "<svg viewBox='38 38 436 436' fill='currentColor'><path fill='currentColor' fill-rule='evenodd' d='M109.6 237.2C113.9 237.2 119.5 237.3 122.4 239.8C125.4 242.2 126.4 247.8 127.2 252.0C128.0 256.2 127.1 260.8 127.4 265.1C127.7 269.5 128.1 273.9 128.9 278.1C129.6 282.4 132.0 286.7 131.7 290.7C131.5 294.7 130.2 299.7 127.5 302.2C124.7 304.7 119.4 304.5 115.3 305.5C111.1 306.4 106.5 306.5 102.4 307.9C98.3 309.2 94.2 311.2 90.7 313.6C87.1 316.0 83.7 319.1 81.1 322.5C78.5 325.9 76.2 329.8 74.8 333.7C73.4 337.7 72.5 342.0 72.5 346.1C72.6 350.3 73.4 354.7 75.2 358.4C76.9 362.1 79.8 365.8 83.1 368.5C86.4 371.1 90.7 373.1 94.8 374.2C99.0 375.3 103.7 375.4 108.0 375.0C112.3 374.7 116.7 373.4 120.7 371.9C124.8 370.4 128.7 368.3 132.3 365.8C135.8 363.4 138.7 359.9 142.0 357.2C145.4 354.6 148.5 350.6 152.1 350.0C155.8 349.4 160.4 351.4 163.9 353.5C167.3 355.7 169.8 359.8 172.9 362.8C176.0 365.9 179.2 368.7 182.5 371.6C185.7 374.5 189.4 377.0 192.3 380.2C195.2 383.4 199.1 387.1 199.7 390.8C200.3 394.6 197.9 399.2 195.8 402.7C193.7 406.3 189.3 408.6 186.9 412.1C184.4 415.7 182.5 419.8 181.2 424.0C179.9 428.1 179.1 432.5 179.1 436.8C179.1 441.1 179.5 445.8 181.1 449.8C182.6 453.8 185.1 458.0 188.4 460.7C191.6 463.5 196.2 465.5 200.4 466.1C204.5 466.7 209.3 465.7 213.2 464.2C217.2 462.8 220.8 460.1 224.0 457.4C227.2 454.6 230.0 451.3 232.3 447.8C234.7 444.3 236.7 440.4 238.1 436.3C239.4 432.3 238.8 427.4 240.4 423.6C242.1 419.9 244.5 415.5 247.8 413.8C251.2 412.1 256.2 413.2 260.4 413.5C264.6 413.8 268.9 415.1 273.2 415.7C277.5 416.4 281.9 416.9 286.2 417.3C290.5 417.6 294.9 417.9 299.3 417.9C303.6 417.9 308.0 417.7 312.3 417.1C316.7 416.6 321.0 415.7 325.2 414.7C329.4 413.8 333.6 412.5 337.8 411.3C341.9 410.1 346.0 408.7 350.1 407.4C354.3 406.1 358.4 404.2 362.7 403.6C366.9 403.0 371.4 403.6 375.8 403.6C380.2 403.6 384.6 403.8 388.9 403.4C393.2 403.0 398.0 402.9 401.6 401.0C405.2 399.1 408.8 395.6 410.7 391.9C412.6 388.3 413.5 383.3 412.9 379.2C412.3 375.1 409.9 370.4 407.0 367.4C404.1 364.4 399.4 363.0 395.4 361.2C391.4 359.4 387.2 358.1 383.1 356.7C379.0 355.3 374.8 353.8 370.7 352.6C366.6 351.3 362.6 349.4 358.4 349.0C354.3 348.7 350.0 349.5 345.9 350.3C341.7 351.2 337.7 353.2 333.5 354.3C329.3 355.5 325.1 356.4 320.8 357.2C316.5 357.9 312.2 358.6 307.9 358.9C303.6 359.2 299.2 359.3 294.8 359.0C290.5 358.7 286.2 358.2 281.9 357.3C277.7 356.4 273.5 355.1 269.4 353.8C265.3 352.4 261.3 350.8 257.3 349.2C253.4 347.5 249.4 345.7 245.6 343.7C241.8 341.7 237.9 339.6 234.3 337.1C230.7 334.6 227.2 332.0 224.0 329.0C220.9 326.0 217.9 322.7 215.2 319.2C212.6 315.8 210.2 312.1 208.0 308.3C205.8 304.6 203.8 300.7 202.0 296.7C200.1 292.8 198.4 288.8 197.0 284.7C195.6 280.6 194.4 276.4 193.5 272.1C192.7 267.8 192.2 263.5 192.0 259.2C191.8 254.8 192.0 250.5 192.3 246.2C192.7 241.9 193.3 237.6 194.0 233.3C194.7 229.1 195.6 224.9 196.7 220.7C197.7 216.5 198.9 212.3 200.4 208.2C201.9 204.1 203.7 200.1 205.8 196.3C207.9 192.5 210.4 188.8 213.1 185.4C215.8 181.9 218.9 178.8 222.0 175.8C225.2 172.7 228.5 169.9 231.9 167.3C235.4 164.6 238.9 162.1 242.6 159.8C246.3 157.5 250.1 155.3 254.1 153.6C258.1 151.8 262.2 150.4 266.4 149.2C270.6 148.1 274.9 147.4 279.2 146.8C283.5 146.3 287.8 146.1 292.2 146.0C296.5 145.8 300.8 145.9 305.1 146.2C309.4 146.4 313.7 146.7 318.0 147.4C322.3 148.0 326.6 148.9 330.7 150.2C334.9 151.5 339.0 153.2 342.9 155.2C346.8 157.1 350.5 159.5 354.1 161.9C357.6 164.4 360.9 167.3 364.3 170.1C367.6 172.9 370.5 176.4 374.1 178.7C377.6 181.0 381.7 182.9 385.8 184.0C389.9 185.1 394.3 185.6 398.6 185.3C402.8 185.1 407.3 184.3 411.3 182.7C415.3 181.1 419.3 178.7 422.5 175.7C425.7 172.8 428.5 168.9 430.4 165.0C432.2 161.1 433.2 156.4 433.5 152.1C433.7 147.8 432.5 143.5 431.9 139.2C431.2 134.9 428.6 130.0 429.6 126.3C430.7 122.6 435.1 119.6 438.2 116.7C441.4 113.9 445.7 112.0 448.7 109.0C451.8 106.0 454.5 102.4 456.6 98.7C458.7 95.0 460.4 90.9 461.4 86.7C462.4 82.6 463.0 78.2 462.8 74.0C462.6 69.7 461.9 65.2 460.2 61.4C458.4 57.5 455.7 53.5 452.4 50.8C449.0 48.1 444.4 46.2 440.2 45.4C435.9 44.7 431.1 45.2 426.9 46.3C422.7 47.4 418.6 49.5 415.0 51.8C411.4 54.1 408.1 57.1 405.1 60.2C402.2 63.3 399.5 66.8 397.3 70.5C395.1 74.2 394.7 79.1 392.2 82.4C389.7 85.7 386.1 89.5 382.3 90.4C378.5 91.3 373.8 89.0 369.6 87.8C365.5 86.6 361.5 84.7 357.4 83.2C353.3 81.8 349.3 80.3 345.1 79.1C341.0 77.8 336.8 76.5 332.5 75.5C328.3 74.5 324.0 73.7 319.6 73.2C315.3 72.7 310.9 72.5 306.6 72.4C302.2 72.4 297.8 72.8 293.5 73.2C289.1 73.5 284.8 74.0 280.5 74.6C276.2 75.2 271.9 75.8 267.7 76.6C263.4 77.4 259.1 78.2 254.9 79.3C250.7 80.5 246.6 81.8 242.5 83.3C238.5 84.9 234.5 86.6 230.6 88.5C226.6 90.3 222.9 93.4 218.8 94.5C214.7 95.6 209.3 96.7 205.9 95.0C202.5 93.4 200.6 88.4 198.4 84.7C196.1 81.0 195.1 76.5 192.6 72.9C190.1 69.4 186.9 66.0 183.4 63.4C179.9 60.8 175.8 58.7 171.7 57.4C167.6 56.0 163.0 55.2 158.8 55.4C154.6 55.5 150.0 56.4 146.3 58.4C142.6 60.3 138.9 63.4 136.6 66.8C134.3 70.3 132.9 74.9 132.4 79.1C131.9 83.2 132.6 87.8 133.6 91.9C134.7 96.0 136.6 100.0 138.7 103.6C140.9 107.3 143.5 110.8 146.5 113.8C149.4 116.9 153.7 119.0 156.5 122.0C159.3 125.1 162.9 128.5 163.4 132.1C163.9 135.7 161.4 139.8 159.6 143.6C157.8 147.3 154.8 150.8 152.6 154.5C150.5 158.2 148.5 162.1 146.5 166.0C144.5 169.9 143.6 174.8 140.8 177.8C138.0 180.7 133.6 183.6 129.8 183.8C126.1 184.0 122.1 180.5 118.2 178.7C114.4 177.0 110.6 174.5 106.5 173.1C102.5 171.8 98.2 171.0 93.9 170.6C89.7 170.2 85.3 170.2 81.1 170.7C76.9 171.2 72.5 172.0 68.6 173.6C64.6 175.2 60.5 177.3 57.3 180.2C54.2 183.1 51.3 187.1 49.7 191.1C48.2 195.1 47.8 200.0 48.2 204.2C48.7 208.5 50.5 212.8 52.6 216.6C54.7 220.3 57.6 223.8 60.7 226.7C63.9 229.7 67.6 232.3 71.4 234.3C75.2 236.3 79.5 237.8 83.7 238.7C87.9 239.6 92.4 239.9 96.7 239.6C101.0 239.4 105.3 237.1 109.6 237.2Z'/><path fill='currentColor' d='M336.0 215.5C331.7 214.9 327.1 215.9 322.7 216.0C318.2 216.0 313.8 215.6 309.3 215.6C304.8 215.7 299.9 214.9 295.9 216.5C292.0 218.1 287.7 221.6 285.6 225.3C283.5 229.0 283.7 234.2 283.4 238.6C283.1 243.1 283.8 247.6 283.9 252.1C284.0 256.6 283.4 261.2 283.9 265.5C284.5 269.9 284.8 275.0 287.1 278.4C289.4 281.9 293.7 284.9 297.7 286.3C301.7 287.7 306.5 286.7 311.0 286.8C315.4 286.8 319.9 286.6 324.4 286.6C328.8 286.7 333.4 288.0 337.7 287.3C342.1 286.6 347.1 285.4 350.3 282.7C353.5 279.9 355.8 275.0 356.9 270.8C357.9 266.5 356.8 261.7 356.7 257.2C356.6 252.7 356.5 248.2 356.4 243.7C356.2 239.3 357.2 234.4 355.9 230.3C354.6 226.3 351.9 221.7 348.6 219.3C345.3 216.8 340.4 216.0 336.0 215.5Z'/></svg>";
  // Sharp five-point star (Material 'star' geometry): straight edges, mitred tips. Outline unstarred, filled via CSS when starred.
  ICONS.star = ['1.8', "<path d='M12 17.27L18.18 21l-1.64-7.03L22 9.24l-7.19-.61L12 2 9.19 8.63 2 9.24l5.46 4.73L5.82 21z' stroke-linejoin='miter' stroke-miterlimit='10'/>"];
  // The canvas rail's glyph: a workspace is a canvas (collections keep the folder).
  ICONS['chev-l'] = ['1.75', "<path d='m15 18-6-6 6-6'/>"]; ICONS['chev-r'] = ['1.75', "<path d='m9 18 6-6-6-6'/>"];
  ICONS.canvas = ['1.5', "<path d='M7.5 4h9A4.5 4.5 0 0 1 21 8.5v5a4.5 4.5 0 0 1-4.5 4.5H9.8c-1.3 1.3-3 2.1-5.2 2.3.8-.9 1.2-1.9 1.3-2.9A4.5 4.5 0 0 1 3 13.5v-5A4.5 4.5 0 0 1 7.5 4Z'/>"];
  ICONS['panel-left-close'] = ['1.6', "<rect width='18' height='18' x='3' y='3' rx='2'/><path d='M9 3v18'/><path d='m16 15-3-3 3-3'/>"];
  ICONS['panel-left-open'] = ['1.6', "<rect width='18' height='18' x='3' y='3' rx='2'/><path d='M9 3v18'/><path d='m14 9 3 3-3 3'/>"];
  ICONS['panel-right-close'] = ['1.6', "<rect width='18' height='18' x='3' y='3' rx='2'/><path d='M15 3v18'/><path d='m8 9 3 3-3 3'/>"];
  ICONS['panel-right-open'] = ['1.6', "<rect width='18' height='18' x='3' y='3' rx='2'/><path d='M15 3v18'/><path d='m10 15-3-3 3-3'/>"];
  ICONS['chevrons-right'] = ['1.8', "<path d='m6 17 5-5-5-5'/><path d='m13 17 5-5-5-5'/>"];
  ICONS['chevrons-left'] = ['1.8', "<path d='m11 17-5-5 5-5'/><path d='m18 17-5-5 5-5'/>"];
  function pclose() { return '<span class="cm-pclose" data-act="detailstoggle" title="Hide details  i">' + ic('chev-r', 17) + '</span>'; }
  // Menu glyph -> icon, as in views/menu/shell.rs icon_of.
  var GLYPH = { home: 'house', clock: 'clock', star: 'star', running: 'circle-play', alert: 'circle-alert', info: 'info',
    archive: 'archive', trash: 'trash', folder: 'folder-closed', folderopen: 'folder-closed', file: 'file', filetext: 'file-lines',
    diff: 'diff', terminal: 'terminal-wide', search: 'search', filter: 'funnel', check: 'check', x: 'x', plus: 'plus',
    message: 'message-square', note: 'note', branch: 'git-branch', down: 'chevron-down', workflow: 'canvas',
    tree: 'list-tree', refresh: 'rotate-cw', sun: 'sun', server: 'server', list: 'list', panel: 'app-window' };
  function ic(name, size, style) {
    var d = ICONS[GLYPH[name] || name];
    if (!d) return '';
    var s = size || 15;
    return '<svg width="' + s + '" height="' + s + '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="' + d[0] +
      '" stroke-linecap="round" stroke-linejoin="round"' + (style ? ' style="' + style + '"' : '') + '>' + d[1] + '</svg>';
  }
  function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;'); }

  /* ---------- small html helpers ---------- */
  // Agents as monochrome marks (drawn by hand, simplified): Claude Code = 12 tapered rays, Codex CLI = a six-fold interlocking knot.
  var AGENT_SVG = {
    'Claude Code': "<path fill='currentColor' d='m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z'/>",
    'Codex CLI': "<path fill='currentColor' fill-rule='evenodd' clip-rule='evenodd' d='M8.086.457a6.105 6.105 0 013.046-.415c1.333.153 2.521.72 3.564 1.7a.117.117 0 00.107.029c1.408-.346 2.762-.224 4.061.366l.063.03.154.076c1.357.703 2.33 1.77 2.918 3.198.278.679.418 1.388.421 2.126a5.655 5.655 0 01-.18 1.631.167.167 0 00.04.155 5.982 5.982 0 011.578 2.891c.385 1.901-.01 3.615-1.183 5.14l-.182.22a6.063 6.063 0 01-2.934 1.851.162.162 0 00-.108.102c-.255.736-.511 1.364-.987 1.992-1.199 1.582-2.962 2.462-4.948 2.451-1.583-.008-2.986-.587-4.21-1.736a.145.145 0 00-.14-.032c-.518.167-1.04.191-1.604.185a5.924 5.924 0 01-2.595-.622 6.058 6.058 0 01-2.146-1.781c-.203-.269-.404-.522-.551-.821a7.74 7.74 0 01-.495-1.283 6.11 6.11 0 01-.017-3.064.166.166 0 00.008-.074.115.115 0 00-.037-.064 5.958 5.958 0 01-1.38-2.202 5.196 5.196 0 01-.333-1.589 6.915 6.915 0 01.188-2.132c.45-1.484 1.309-2.648 2.577-3.493.282-.188.55-.334.802-.438.286-.12.573-.22.861-.304a.129.129 0 00.087-.087A6.016 6.016 0 015.635 2.31C6.315 1.464 7.132.846 8.086.457zm-.804 7.85a.848.848 0 00-1.473.842l1.694 2.965-1.688 2.848a.849.849 0 001.46.864l1.94-3.272a.849.849 0 00.007-.854l-1.94-3.393zm5.446 6.24a.849.849 0 000 1.695h4.848a.849.849 0 000-1.696h-4.848z'/>"
  };
  /* Antigravity (post-v0): the real Antigravity logo, the same as the canvas (index.html AGY_SVG); sage. Its marks carry data-postv0, so v0 hides them. */
  AGENT_SVG.Antigravity = "<path fill='currentColor' d='M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z'/>";
  function agentIcon(name, size) {
    var k = name === 'Claude Code' ? 'claude' : name === 'Antigravity' ? 'agy' : 'codex', z = size || 13;
    return '<span class="cm-ag ' + k + '" title="' + esc(name) + '"' + (k === 'agy' ? ' data-postv0' : '') + '><svg width="' + z + '" height="' + z + '" viewBox="0 0 24 24">' + AGENT_SVG[name] + '</svg></span>';
  }
  /* Owner 2026-12-02: a workspace is not one agent. Its row shows only its main agent's mark; the selected row pops the other agents used in it out beside the name (no stacked marks). */
  function agentsPop(others) {
    if (!others || !others.length) return '';
    return '<span class="cm-agx" title="Also used here: ' + esc(others.join(', ')) + '">' + others.map(function (a) { return agentIcon(a, 13); }).join('') + '</span>';
  }
  /* A chat that handed work to Antigravity: a small sage AGY badge after its own mark (post-v0). */
  function agyBadge() { return '<span class="cm-agyb" data-postv0 title="Handed work to an Antigravity subagent"><svg width="10" height="10" viewBox="0 0 24 24">' + AGENT_SVG.Antigravity + '</svg>AGY</span>'; }
  // "clerse / Permission timeouts, Claude Code" -> the trailing agent name becomes its glyph.
  function withAgent(text) {
    var m = /^(.*?)(Claude Code|Codex CLI)(.*)$/.exec(text);
    return m ? esc(m[1]) + agentIcon(m[2], 14) + esc(m[3]) : esc(text);
  }
  // The canvas header's status pill (waiting.html #demo-meta): live = breathing dot, ask = orange, fail = red; idle = no pill.
  var T0 = {};
  function pillText(kind, sec, key) {
    if (!T0[key]) T0[key] = Date.now();
    var el = Math.floor((Date.now() - T0[key]) / 1000);
    if (kind === 'ask') return Math.max(0, sec - el) + ' s';
    var t = sec + el;
    return Math.floor(t / 60) + ':' + ('0' + (t % 60)).slice(-2);
  }
  function pill(state, label, sec, key) {
    var kind = state === 'waiting' ? 'ask' : state === 'fail' ? 'fail' : 'live';
    return '<span class="cm-pill ' + kind + '" data-k="' + esc(key) + '" data-kind="' + kind + '" data-sec="' + (sec || 0) + '"><i></i><span class="pl2">' + esc(label) + '</span>' +
      (sec != null && kind !== 'fail' ? ' <span class="pt2">' + pillText(kind, sec, key) + '</span>' : '') + '</span>';
  }
  function tickPills() {
    if (!root) return;
    [].forEach.call(root.querySelectorAll('.cm-pill[data-k] .pt2'), function (el) {
      var p = el.parentNode; el.textContent = pillText(p.dataset.kind, +p.dataset.sec, p.dataset.k);
    });
  }
  function dot(state, cls) { return state && state !== 'none' ? '<i class="cm-dot ' + state + (cls ? ' ' + cls : '') + '"></i>' : ''; }
  function dotbox(state) { return '<span class="cm-dotbox">' + dot(state) + '</span>'; }
  // A thread is a canvas: the canvas glyph (flow) with its status as a small dot on it; a branch gets the git-branch glyph.
  function tico(state, branch) {
    return '<span class="cm-cico">' + ic(branch ? 'git-branch' : 'flow', 14) + (state && state !== 'none' ? '<i class="cm-sd ' + state + '"></i>' : '') + '</span>';
  }
  function kbd(k) { return '<span class="cm-kbd">' + (k === '\u21b5' ? ic('corner-down-left', 11) : esc(k)) + '</span>'; }
  function chip(label, o) {
    o = o || {};
    return '<span class="cm-chip' + (o.on ? ' on' : '') + (o.tall ? ' tall' : '') + '"' + (o.attr || '') + '>' +
      (o.dot ? dot(o.dot, 'sm') : '') + (o.icon ? ic(o.icon, 14, 'color:var(--t2)') : '') + esc(label) +
      (o.count != null ? '<span class="n">' + o.count + '</span>' : '') +
      (o.dropdown ? ic('chevron-down', 13, 'color:var(--hint)') : '') + '</span>';
  }
  function btn(b, extra) {
    return '<span class="cm-btn ' + b.style + (b.muted ? ' muted' : '') + '" data-key="' + esc(b.key) + '">' +
      kbd(b.key) + esc(b.label) + '</span>';
  }
  function head(label, count, unit) {
    return '<div class="cm-head"><span>' + esc(label) + '</span>' + (count != null ? '<span class="n">' + count + '</span>' : '') +
      (unit ? '<span class="u">' + esc(unit) + '</span>' : '') + '</div>';
  }

  /* ---------- data (menu_fixtures.rs) ---------- */
  var HINTS_HOME = [['j k', 'move'], ['\u21b5', 'open'], ['space', 'mark'], ['s', 'star'], ['u', 'undo'], ['/', 'filter'], ['i', 'details'], ['b', 'sidebar']];
  var NAV = [
    { id: 'home', g: 'home', l: 'Home' },
    { id: 'recent', g: 'clock', l: 'Recent' },
    { id: 'starred', g: 'star', l: 'Starred', c: 3 },
    { id: 'archive', g: 'archive', l: 'Archive', c: 4 }
  ];
  var COLLECTIONS = [['Clerse', 3], ['Desktop', 3], ['School', 1], ['Career', 1], ['Learning', 2], ['Unsorted', 3]];
  var CC = 'Claude Code', CX = 'Codex CLI', AG = 'Antigravity';
  function W(name, coll, threads, agent, last, st) { return { name: name, coll: coll, threads: threads, agent: agent, last: last, st: st || null }; }
  var WORKSPACES = [
    W('clerse', 'Clerse', 2, CC, '4 min ago', ['waiting', 'waiting on you', 41]),
    W('quickshell-bar', 'Desktop', 5, CX, '12 min ago', ['running', 'writing', 52]),
    W('eecs482-p3-pager', 'School', 7, CC, '20 min ago', ['running', 'running tests', 48]),
    W('nvim-config', 'Desktop', 3, CC, '1 h ago'),
    W('dotfiles', 'Desktop', 9, CC, '3 h ago'),
    W('eecs482-p4-fs', 'Unsorted', 2, CC, 'today 9:12'),
    W('optiver-oa-prep', 'Career', 5, CC, 'yesterday'),
    W('qt-rust-bridge', 'Learning', 4, CX, 'yesterday'),
    W('gpui-playground', 'Clerse', 4, CC, '2 days ago'),
    W('linalg-notes', 'Unsorted', 1, CC, 'Nov 25'),
    W('gitoxide-worktrees', 'Learning', 6, CC, 'Nov 24'),
    W('class-planner', 'Unsorted', 3, CX, 'Nov 20'),
    W('cpp-hotpath-ports', 'Clerse', 8, CC, 'Nov 19')
  ];
  [['clerse', [CX, AG]], ['quickshell-bar', [CC]], ['eecs482-p3-pager', [AG]], ['dotfiles', [CX]], ['qt-rust-bridge', [CC, AG]]].forEach(function (o) { WORKSPACES.filter(function (w) { return w.name === o[0]; })[0].others = o[1]; });   /* other agents used in the workspace, besides its main one */
  ['clerse', 'nvim-config', 'dotfiles'].forEach(function (n) { WORKSPACES.filter(function (w) { return w.name === n; })[0].star = true; });
  var ARCHIVE = [W('old-experiments', 'Unsorted', 2, CC, 'Oct 12'), W('advent-of-code', 'Learning', 6, CC, 'Oct 3'), W('resume-site', 'Career', 3, CX, 'Sep 28'), W('ocaml-playground', 'Learning', 1, CC, 'Sep 14')];
  var TITLES = { home: 'Home', recent: 'Recent', starred: 'Starred', archive: 'Archive', trash: 'Trash' };
  var EMPTY = { starred: ['No starred workspaces', 'Press s on a workspace to star it.'], trash: ['Trash is empty', 'Workspaces you delete wait here before they are gone.'],
    running: ['Nothing is running', 'Chats that are working or waiting on you show up here.'], archive: ['Nothing archived', ''], recent: ['No recent workspaces', ''] };
  var PICKUPS = [
    { ws: 'clerse', co: 'Clerse', dot: 'waiting', sec: 41, title: 'Permission timeouts', body: 'Wants to run <code>cargo clippy</code> before it finishes. Settings change is done.', status: 'Waiting on you', time: '41 s left' },
    { ws: 'eecs482-p3-pager', co: 'School', dot: 'running', sec: 48, title: 'Clock algorithm', body: 'Second-chance clock over resident pages. make test is running, 11 of 14 passing.', status: 'Running', time: '0:48' },
    { ws: 'quickshell-bar', co: 'Desktop', dot: 'running', sec: 52, title: 'Battery widget', body: 'Reading UPower over D-Bus so the bar updates without polling.', status: 'Running in Codex CLI', time: '0:52' }
  ];
  var FILTERS = [
    ['Status', ['All', 'Waiting on you', 'Running', 'Idle']],
    ['Agent', ['All', CC, CX]]
  ];
  function lsGet(k) { try { return localStorage.getItem('clerse.menu.' + k) !== '0'; } catch (e) { return true; } }
  function lsSet(k, on) { try { localStorage.setItem('clerse.menu.' + k, on ? '1' : '0'); } catch (e) {} }
  function picksOpen() { try { return localStorage.getItem('clerse.menu.picks') !== '0'; } catch (e) { return true; } }
  function setPicks(on) { try { localStorage.setItem('clerse.menu.picks', on ? '1' : '0'); } catch (e) {} S.picks = on; }
  var COLS = ['Name', 'Collection', 'Chats', 'Agent', 'Last active', 'Status'];
  var COLW = [236, 124, 78, 124, 115, 0];
  var DETAIL = {
    recent: [['waiting', 'Permission timeouts', 'waiting'], ['running', 'Clock algorithm', 'running'], ['running', 'Per-tool timeouts', 'writing'], ['waiting', 'Restart safety', 'waiting']],
    latest: [['diff', 'ipc.rs', ['+38', '\u221212']], ['diff', 'settings.rs', ['+22', '\u22124']], ['terminal', 'cargo test', '14 passed'], ['filetext', 'design-v0.pdf', '12 pages']]
  };

  /* ---------- state ---------- */
  var S = { L: { icons: false, side: true, mainW: 1000 }, screen: 'home', overlay: null, cur: 0, tab: 0, filters: [0, 0], showSide: lsGet('details'), showSb: lsGet('sidebar'), coll: null, picks: picksOpen(), list: 'home', newColls: [], newMenu: false, addColl: null, pop: null, sort: 4, asc: false, search: null,
    col: 2, c0: 0, c1: 0, c2: 0, fcur: 0, ftab: 0, marked: { 5: true, 9: true, 11: true }, ocur: -1, mv: 0,
    pending: PENDING_INIT(), decided: null, icur: 0, ifilter: null,
    set: { sec: 2, row: 0, timeout: 60, when: 0, whenOpen: false, toggles: [true, true, true, false] }, pal: { text: '', row: 0, open: false }, palOnly: false };
  function PENDING_INIT() { return []; } // filled at the end of the script, once PENDING exists
  var root = null, DATA = 'filled', onOpenThread = null, onNewChat = null, onNewWorkspace = null, onLiveChats = null;
  function blank() { return DATA === 'blank'; }
  function empty(msg, sub, btnLabel) {
    return '<div class="cm-empty"><div class="m">' + msg + '</div>' + (sub ? '<div class="s">' + sub + '</div>' : '') + (btnLabel ? '<span class="cm-btn primary" data-act="new">' + ic('plus', 14) + btnLabel + '</span>' : '') + '</div>';
  }

  /* ---------- shell ---------- */
  function searchHint() {
    if (S.screen === 'columns' || S.screen === 'files') return 'Search Clerse';
    if (S.screen !== 'home') return 'Search workspaces, chats and files';
    return 'Search ' + (S.coll || TITLES[S.list] || 'Home');
  }
  function topbar(view) {
    var views = ['list', 'layout-grid', 'columns-3'];
    var viewIdx = { home: 0, inbox: 0, organize: 0, files: 1, columns: 2 }[S.screen];
    return '<div class="cm-top"><div class="cm-brand" role="button" title="Back to the canvas"' + (S.L.icons ? ' style="width:68px;padding-left:24px"' : ' style="width:240px"') + '><span class="mk">' + MARK.replace("viewBox", 'width="24" height="24" viewBox') + '</span>' + (S.L.icons ? '' : '<b>clerse</b>') + '<span class="cm-tgl' + (S.L.icons ? ' out' : '') + '" data-act="sbtoggle" title="' + (S.L.icons ? 'Expand' : 'Collapse') + ' sidebar  b">' + ic(S.L.icons ? 'chev-r' : 'chev-l', 17) + '</span>' + '</div>' +
      '<div class="cm-sw"><div class="cm-search' + (S.pal && S.pal.open ? ' foc' : '') + (S.L.mainW < 420 ? ' nokeys' : '') + '" data-act="search">' + ic('search', 15, 'color:var(--hint)') + '<span>' +
      (S.search != null ? '<input class="cm-sinput" value="' + esc(S.search) + '" placeholder="Filter">' : searchHint()) +
      '</span><span class="cm-keys">' + kbd('Ctrl') + kbd('K') + '</span></div></div><div class="cm-ctl' + (S.L.side ? ' wide' : S.L.strip ? ' strip' : '') + '"><div class="cm-ctli">' +
      (blank() ? '' : chip('4 live', { dot: 'running', tall: true, on: S.filters[0] === 2 && S.screen === 'home', attr: ' data-act="live" title="Show running workspaces"' })) + '<div style="width:15px;flex:none"></div>' +
      '<div class="cm-seg">' + views.map(function (v, i) {
        return '<button class="' + (i === viewIdx ? 'on' : '') + '" data-act="view" data-i="' + i + '">' + ic(v, 16) + '</button>';
      }).join('') + '</div><div class="cm-sun" data-act="settings">' + ic('sun', 16) + '</div></div></div></div>';
  }
  function navRow(id, g, label, count, alert, cur) {
    return '<div class="cm-nav cm-hit' + (cur ? ' cur' : '') + '" data-act="nav" data-id="' + id + '"><div>' + ic(g, 15) + '<span class="l">' + esc(label) + '</span>' +
      (count != null ? '<span class="c' + (alert ? ' alert' : '') + '">' + count + '</span>' : '') + '</div></div>';
  }
  function collNames() { return (blank() ? [] : COLLECTIONS.map(function (c) { return c[0]; })).concat(S.newColls); }
  function navCount(id) {
    if (blank()) return null;
    if (id === 'starred') return WORKSPACES.filter(function (w) { return w.star; }).length || null;
    if (id === 'archive') return ARCHIVE.length;
    return null;
  }
  // Icon-only sidebar: each row also carries an "extension" (label + count) that slides out on hover/focus.
  function sidebar(sc) {
    return sidebarRaw(sc).replace(/<span class="l">([^<]*)<\/span>(<span class="(?:c|cm-badge)[^>]*>[^<]*<\/span>)?/g, function (m, l, c) { return m + '<span class="xt"><span>' + l + '</span>' + (c || '') + '</span>'; })
      .replace(/<div class="cm-nav cm-hit/g, '<div tabindex="0" class="cm-nav cm-hit');
  }
  function sidebarRaw(sc) {
    var h = '<div class="cm-sidebar' + (S.L.icons ? ' ic' : '') + '">' + '' + '<div class="cm-newwrap"><div class="cm-new" data-act="new">' + ic('plus', 16) + 'New</div>' +
      (S.newMenu ? '<div class="cm-pop cm-newpop">' + [['workspace', 'New workspace'], ['chat', 'New chat'], ['collection', 'New collection']].map(function (m) { return '<div data-act="newitem" data-k="' + m[0] + '">' + m[1] + '</div>'; }).join('') + '</div>' : '') +
      '</div><div class="cm-navs cm-scroll">';
    NAV.forEach(function (n) { h += navRow(n.id, n.g, n.l, navCount(n.id), false, sc.current === n.l); });
    h += '<div class="cm-sh"><span>Collections</span><span class="cm-plus" data-act="addcoll" title="New collection">' + ic('plus', 14) + '</span></div>';
    collNames().forEach(function (c) {
      var n = blank() ? 0 : WORKSPACES.filter(function (w) { return w.coll === c; }).length;
      h += navRow('c:' + c, 'folder', c, n || (S.newColls.indexOf(c) >= 0 ? 0 : null), false, sc.current === c);
    });
    if (S.addColl !== null) h += '<div class="cm-nav"><div class="cm-addc">' + ic('folder', 15) + '<input class="cm-cinput" value="' + esc(S.addColl) + '" placeholder="New collection" spellcheck="false"></div></div>';
    var np = blank() ? 0 : S.pending.length;
    return h + '</div>' + navRow('trash', 'trash', 'Trash', null, false, sc.current === 'Trash') + '<div class="cm-nav cm-hit cm-inboxrow" data-act="nav" data-id="inbox"><div>' + ic('alert', 15) + '<span class="l">Waiting on you</span>' + (np ? '<span class="cm-badge' + (np < 10 ? ' one' : '') + '">' + np + '</span>' : '') + '</div></div>' + '<div class="cm-nav cm-hit" data-act="canvas" title="Back to the canvas"><div>' + '<span class="cm-cmark">' + MARK.replace("viewBox", 'width="15" height="15" viewBox') + '</span><span class="l">Canvas</span></div></div>' +       '<div class="cm-daemon" data-act="daemon">' + ic('server', 13) + '<div><div class="a">Daemon running</div><div class="b">' + (blank() ? '0 workspaces, 0 chats' : '13 workspaces, 81 chats') + '</div></div></div></div>';
  }
  function estText(t, size) { return String(t).length * size * 0.5; }
  function estKbd(k) { return Math.max(18, 8 + k.length * 6.4); }
  function status(st) {
    var used = 40 + estText(st.loc, 12) + estText(st.pos, 12) + estText(st.extra || '', 12) + 44, hints = [];
    var hw = function (h) { var keys = h[0].split(' '); return 22 + keys.reduce(function (a, k) { return a + estKbd(k); }, 0) + 6 * (keys.length - 1) + 7 + estText(h[1], 12); };
    st.hints.forEach(function (h) { if (h[2]) used += hw(h); });   /* a 'keep' hint (the ?) is never the one that drops */
    for (var i = 0; i < st.hints.length; i++) {
      var h = st.hints[i];
      if (!h[2]) { used += hw(h); if (used > S.L.mainW) { for (var j = i; j < st.hints.length; j++) if (st.hints[j][2]) hints.push(st.hints[j]); break; } }
      hints.push(h);
    }
    return '<div class="cm-status"><div class="l"><b>' + esc(st.loc) + '</b><span>' + esc(st.pos) + '</span><span>' + esc(st.extra || '') + '</span></div><div class="r">' +
      hints.map(function (h) {
        return '<div class="h"' + (h[2] ? ' data-act="keys" style="cursor:pointer"' : '') + '><i>' + h[0].split(' ').map(kbd).join('') + '</i><span>' + esc(h[1]) + '</span></div>';
      }).join('') + '</div></div>';
  }
  function frame(sc) {
    var L = S.L, side = sc.side && L.side;
    return topbar() + '<div class="cm-body">' + sidebar(sc) +
      '<div class="cm-card cm-main"><div class="cm-pad' + (sc.bleed ? ' bleed' : '') + '"><div class="cm-inner cm-scroll">' + sc.main + '</div></div>' + status(sc.status) + '</div>' +
      (side ? '<div class="cm-card cm-side"' + (sc.sideWide ? ' style="width:692px"' : '') + '>' + sc.side + '</div>' : '') + (side ? '' : L.strip ? '<div class="cm-strip" data-act="detailstoggle" title="Show details (i)">' + ic('chev-l', 17) + '</div>' : '<div style="width:16px;flex:none"></div>') + '</div>';
  }

  /* ---------- home ---------- */
  function rows() {
    var L = S.list, src = L === 'archive' ? ARCHIVE : WORKSPACES;
    var r = (blank() || L === 'trash' ? [] : src).map(function (w, i) { return Object.assign({ i: L === 'archive' ? -1 : i }, w); });
    if (L === 'recent') r = r.slice(0, 8);
    if (L === 'starred') r = r.filter(function (w) { return w.star; });
    var f = S.filters;
    if (S.coll) r = r.filter(function (w) { return w.coll === S.coll; });
    if (f[0] === 1) r = r.filter(function (w) { return w.st && w.st[0] === 'waiting'; });
    if (f[0] === 2) r = r.filter(function (w) { return w.st && w.st[0] === 'running'; });
    if (f[0] === 3) r = r.filter(function (w) { return !w.st; });
    if (f[1]) r = r.filter(function (w) { return w.agent === FILTERS[1][1][f[1]]; });
    if (S.search) r = r.filter(function (w) { return w.name.indexOf(S.search.toLowerCase()) >= 0; });
    var key = [function (w) { return w.name; }, function (w) { return w.coll; }, function (w) { return w.threads; }, function (w) { return w.agent; }, null, function (w) { return w.st ? w.st[1] : ''; }][S.sort];
    if (key) r.sort(function (a, b) { var x = key(a), y = key(b); return (x < y ? -1 : x > y ? 1 : 0) * (S.asc ? 1 : -1); });
    else if (S.asc) r.reverse();
    return r;
  }
  function tableHead(checkbox, star) {
    var fit = tableFit(S.L.mainW - 56, checkbox, star), flex = false;
    var h = '<div class="cm-th">' + (checkbox ? '<span class="cm-chk"></span><span style="width:4px;flex:none"></span>' : '');
    COLS.forEach(function (c, i) {
      var f = fit[i];
      if (f.k === 'hidden') return;
      if (f.k === 'flex') flex = true;
      h += '<div class="' + (f.k === 'flex' ? 'fx' : '') + (S.sort === i ? ' on' : '') + '"' + (f.k === 'fixed' ? ' style="width:' + (f.w + (i === 0 ? 28 : 0)) + 'px"' : '') + ' data-act="sort" data-i="' + i + '"><span class="tx">' + c + '</span>' +
        (S.sort === i ? ic('chevron-down', 12, S.asc ? 'transform:rotate(180deg)' : '') : '') + '</div>';
    });
    return h + (flex ? '' : '<div class="fx"></div>') + (star ? '<span class="cm-star-slot"></span>' : '') + '</div>';
  }
  function wsRow(w, cur, idx, o) {
    o = o || {};
    var fit = tableFit(S.L.mainW - 56, !!o.checkbox, !!o.star), flex = false, cells = '';
    function cell(i, cls, txt) {
      var f = fit[i];
      if (f.k === 'hidden') return '';
      return '<div class="' + cls + '" style="width:' + f.w + 'px"><span class="tx">' + esc(txt) + '</span></div>';
    }
    cells += (cur && w.others && fit[0].k !== 'hidden' ? cell(0, 'nm', w.name).replace('</span></div>', '</span>' + agentsPop(w.others) + '</div>') : cell(0, 'nm', w.name)) + cell(1, '', w.coll) + cell(2, 'mo', String(w.threads)) + (fit[3].k === 'hidden' ? '' : '<div class="ag" style="width:' + fit[3].w + 'px">' + agentIcon(w.agent) + '</div>') + cell(4, 'mo', w.last);
    if (fit[5].k !== 'hidden') cells += w.st ? '<div class="st fx">' + pill(w.st[0], w.st[1].split(' ')[0], w.st[2], w.name) + '</div>' : '<div class="fx"></div>';
    else cells += '<div class="fx"></div>';
    return '<div class="cm-tr' + (cur ? ' cur' : '') + (o.marked ? ' marked' : '') + '" data-act="row" data-i="' + idx + '">' +
      (o.checkbox ? '<span class="cm-chk' + (o.marked ? ' on' : '') + '">' + (o.marked ? ic('check', 12) : '') + '</span><span style="width:4px;flex:none"></span>' : '') +
      '<div class="lead">' + agentIcon(w.agent, 14) + '</div>' + cells +
      (o.star ? '<span class="cm-star-slot">' + (w.i >= 0 ? '<span class="cm-star' + (w.star ? ' on' : '') + (S.starPop === w.i ? ' pop' : '') + '" data-act="star" data-i="' + w.i + '">' + ic('star', 14) + '</span>' : '') + '</span>' : '') + '</div>';
  }
  // The active sidebar row follows the location (shell.rs `current`): Home with no filter, else the filter's row.
  function homeCurrent() {
    var f = S.filters;
    if (S.coll) return S.coll;
    if (S.list !== 'home') return TITLES[S.list];
    return f.some(function (x) { return x; }) ? '' : 'Home';
  }
  function homeScreen() {
    var r = rows();
    if (S.cur >= r.length) S.cur = Math.max(0, r.length - 1);
    var L = S.list, h = '<div class="cm-title"' + (S.coll ? ' style="display:flex;align-items:center;gap:12px"' : '') + '>' + (S.coll ? ic('folder-closed', 22, 'color:var(--t2)') + esc(S.coll) : TITLES[L]) + '</div><div class="cm-chips">';
    FILTERS.forEach(function (f, i) {
      var pop = '';
      if (S.pop && S.pop.i === i) {
        pop = '<div class="cm-pop">' + f[1].map(function (o, j) {
          return '<div class="' + (j === S.pop.c ? 'cur' : '') + '" data-act="pick" data-i="' + i + '" data-j="' + j + '"><span class="po">' + (i === 1 && j ? agentIcon(o) : '') + esc(o) + '</span>' + (S.filters[i] === j ? ic('check', 14) : '') + '</div>';
        }).join('') + '</div>';
      }
      h += '<div class="cm-popwrap">' + chip(f[0], { dropdown: true, attr: ' data-act="filter" data-i="' + i + '"' }) + pop + '</div>';
    });
    var picks = !blank() && L === 'home' && !S.coll;
    h += '</div>' + (!picks ? '' : '<div class="cm-lbl cm-pick" data-act="picks">Suggested' + ic('chevron-down', 13, 'margin-left:6px;transition:transform .2s;' + (S.picks ? '' : 'transform:rotate(-90deg)')) + '</div><div class="cm-pwrap' + (S.picks ? '' : ' closed') + '"><div class="cm-pin"><div class="cm-picks">');
    (picks ? PICKUPS : []).forEach(function (p) {
      h += '<div><div class="cm-pc" tabindex="0" role="button" data-act="pcard" data-name="' + esc(p.title) + '"><div class="r1"><span class="nm">' + esc(p.ws) + '</span><span class="co">' + esc(p.co) + '</span></div>' +
        '<div class="r2"><span>' + esc(p.title) + '</span></div><div class="bd">' + p.body + '</div>' +
        '<div class="r4">' + pill(p.dot, p.dot === 'waiting' ? 'waiting on you' : p.status.split(' in ')[0].toLowerCase() === 'running' ? (p.ws === 'quickshell-bar' ? 'writing' : 'running tests') : p.status, p.sec, p.ws + '/card') + (/ in /.test(p.status) ? '<span class="s">in ' + agentIcon(p.status.split(' in ')[1]) + '</span>' : '') + '</div></div></div>';
    });
    h += (picks ? '</div></div></div>' : '') + '<div class="cm-tbl-head"' + (!picks ? ' style="margin-top:28px"' : '') + '>' + head(L === 'home' ? (S.coll ? 'Workspaces' : 'All workspaces') : TITLES[L] + ' workspaces', r.length) + '</div>' + tableHead(false, true);
    if (!r.length) h += S.coll && !WORKSPACES.some(function (w) { return w.coll === S.coll; }) ? empty('No workspaces in ' + esc(S.coll), 'Select workspaces on Home with space and move them here.', '') : blank() && L === 'home' ? empty('No workspaces yet', 'Open a folder to start your first chat.', 'New workspace') : EMPTY[L] && (blank() || !WORKSPACES.length || L === 'trash' || L === 'starred') ? empty(EMPTY[L][0], EMPTY[L][1], '') : empty('No workspaces match', '', '');
    r.forEach(function (w, i) { h += wsRow(w, i === S.cur, i, { star: true }); });
    var w = r[S.cur];
    return {
      current: homeCurrent(), main: h, side: w ? homeSide(w) : '',
      status: { loc: S.coll || TITLES[L], pos: (r.length ? S.cur + 1 : 0) + ' of ' + r.length, extra: 'Sorted by last active', hints: HINTS_HOME }
    };
  }
  function homeSide(w) {
    var rich = w.name === 'clerse';
    var recent = rich ? DETAIL.recent : [[w.st ? w.st[0] : 'idle', 'Main chat', w.st ? w.st[1].split(' ')[0] : w.last]];
    var latest = rich ? DETAIL.latest : [];
    var h = '<div class="cm-sc"><div class="cm-sc-h">' + pclose() + '<div><div class="t">' + esc(w.name) + '</div><div class="p">~/code/' + esc(w.name) + '</div></div></div>' +
      '<div class="cm-tabs">' + ['Details', 'Activity'].map(function (t, i) { return '<div class="' + (i === S.tab ? 'on' : '') + '" data-act="tab" data-i="' + i + '">' + t + '</div>'; }).join('') + '</div>';
    if (S.tab === 1) h += '<div class="cm-sc-b"><div style="padding-top:9px;font-size:13px;color:var(--hint)">No activity recorded</div></div>';
    else {
      h += '<div class="cm-sc-b">' + head('Recent chats', blank() ? 0 : rich ? 2 : w.threads) + '<div style="height:3px"></div>';
      recent.forEach(function (t) {
        h += '<div class="cm-sr">' + agentIcon(w.agent, 14) + '<span class="tn">' + esc(t[1]) + '</span><span class="rt' + (t[0] === 'waiting' ? ' w' : '') + '">' + esc(t[2]) + '</span></div>';
      });
      h += '<div style="height:14px"></div>';
      [['Collection', w.coll], ['Agent', w.agent === CC ? 'Claude Code, Opus 5.5' : w.agent], ['Chats', rich ? '2, with 2 branches open' : String(w.threads)],
        ['Files', rich ? '23 attached' : '\u2014'], ['Last opened', w.last], ['Created', 'Nov 2']].forEach(function (k) {
        h += '<div class="cm-kv"><span class="k">' + k[0] + '</span><span class="v' + (k[2] ? ' m' : '') + '">' + (k[0] === 'Agent' ? agentIcon(k[1].split(', ')[0], 14) + '<span class="agn">' + esc(k[1]) + '</span>' : esc(k[1])) + '</span></div>';
      });
      if (latest.length) {
        h += '<div style="height:15px"></div>' + head('Latest files', 23) + '<div style="height:4px"></div>';
        latest.forEach(function (f) {
          var meta = Array.isArray(f[2]) ? '<span class="d"><span style="color:var(--ok)">' + f[2][0] + '</span><span style="color:var(--bad)">' + f[2][1] + '</span></span>' : '<span class="rt">' + esc(f[2]) + '</span>';
          h += '<div class="cm-sr">' + ic(f[0], 15) + '<span>' + esc(f[1]) + '</span>' + meta + '</div>';
        });
      }
      h += '</div>';
    }
    return h + '<div class="cm-sc-f">' + [{ key: '\u21b5', label: 'Open', style: 'primary' }, { key: 'c', label: 'Canvas', style: 'ghost' }, { key: 'r', label: 'Reader', style: 'ghost' }].map(btn).join('') + '</div></div>';
  }

  /* ---------- columns (menu-2) ---------- */
  function mrow(g, d, label, meta, o) { return Object.assign({ g: g, dot: d, label: label, meta: meta, indent: 0 }, o || {}); }
  function br(d, label, meta, o) { return mrow(null, d, label, meta, Object.assign({ indent: 1, elbow: true }, o || {})); }
  var COL0 = ['clerse', 'gpui-playground', 'cpp-hotpath-ports'], COL0A = ['Claude Code', 'Claude Code', 'Claude Code'], COL0X = [['Codex CLI', 'Antigravity'], null, null];
  var COL1 = [['Chats', '16'], ['Files', '23'], ['Notes', '4'], ['Archive', '3'], ['CLAUDE.md', '2.1k', 'filetext'], ['settings.toml', '412', 'file']];
  var COL2 = [
    mrow(null, 'waiting', 'Permission timeouts', '4 min'), br('running', 'Per-tool timeouts', '2 min', { agy: true }), br('waiting', 'Restart safety', 'waiting'),
    mrow(null, 'idle', 'Permission bridge', '3 h'), br('idle', 'AskUser hook', '1 d'), mrow(null, 'idle', 'Fork primitive', '1 d', { agy: true }),
    mrow(null, 'idle', 'Persist nodes', 'Nov 24'), mrow(null, 'idle', 'turn.send driver', 'Nov 22'), br('idle', 'bezel spike', 'Nov 22'),
    br('idle', 'gpui-flow spike', 'Nov 22'), br('idle', 'Session process', 'Nov 23'), mrow(null, 'idle', 'SQLite store', 'Nov 21', { agy: true }),
    br('idle', 'Try refinery', 'denied', { dim: true }), mrow(null, 'idle', 'Scaffold daemon', 'Nov 20'), mrow(null, 'idle', 'Lua sandbox', 'Nov 19', { ag: 'Codex CLI' }),
    mrow(null, 'idle', 'Fork storage costs', 'Nov 18')
  ];
  var ATTACHED = [['diff', 'ipc.rs', 'crates/daemon/src', ['+38', '\u221212']], ['diff', 'settings.rs', 'crates/daemon/src', ['+9', '\u22121']],
    ['terminal', 'cargo test', '14 passed', '0:21'], ['filetext', 'design-v0.pdf', '12 pages', 'ref']];
  var BRANCHES = [['running', 'Per-tool timeouts', 'adding a per_tool map', 'writing'], ['waiting', 'Restart safety', 'deny on restart rather than replay?', 'waiting']];

  function crumb(path) {
    return '<div class="cm-crumb">' + path.map(function (p, i) {
      return (i ? '<span class="sl">/</span>' : '') + '<span class="' + (i === path.length - 1 ? 'last' : '') + '">' + esc(p) + '</span>';
    }).join('') + '</div>';
  }
  function deltaHtml(a, d, cls) { return '<span class="cm-delta ' + (cls || '') + '"><span style="color:var(--ok)">' + a + '</span><span style="color:var(--bad)">' + d + '</span></span>'; }
  function permCard(o) {
    return '<div class="cm-perm"><div class="t"><span>' + esc(o.title) + '</span><span class="cm-mono">' + esc(o.left) + '</span></div><div class="cmd">' + esc(o.command) + '</div><div class="bs">' +
      o.buttons.map(function (b) { return '<span class="cm-btn ' + b[2] + '" data-act="decide" data-key="' + b[0] + '" data-cmd="' + esc(o.command) + '">' + kbd(b[0]) + esc(b[1]) + '</span>'; }).join('') + '</div></div>';   /* clickable, like the inbox (decides that request) */
  }
  /* The chat list the host keeps (onLiveChats): every chat of the canvas, open or closed, with its status. A closed chat stays here with its dot; Enter puts it back. */
  var liveDot = { working: 'running', waiting: 'waiting' };
  function liveList() { try { return typeof onLiveChats === 'function' ? onLiveChats() || [] : []; } catch (e) { return []; } }
  function col0() { return blank() ? ['clerse'] : COL0; }
  function colRows() {
    var live = S.c0 === 0 ? liveList() : [], rows = blank() ? [] : COL2.map(function (r) { return Object.assign({}, r); });
    live.slice().reverse().forEach(function (c) {
      var m = rows.filter(function (r) { return !r.elbow && r.label === c.title && !r.live; })[0], d = liveDot[c.state] || 'idle';
      if (m) { m.dot = d; m.live = c; if (c.closed) m.meta = 'closed'; }
      else rows.unshift(mrow(null, d, c.title, c.closed ? 'closed' : c.state === 'done' ? 'just now' : c.state, { live: c }));
    });
    return rows;
  }
  function thRow(r, i, c) {
    var st = c === 2 && i === S.c2 ? 'cursor' : i === S.c2 ? 'current' : '';
    return '<div class="cm-hit"><div class="cm-mr th' + (st ? ' ' + st : '') + (r.dim ? ' dim' : '') + '" data-act="mrow" data-col="2" data-i="' + i + '" style="padding-left:' + (10 + 22 * r.indent) + 'px">' +
      (r.elbow ? '<i class="cm-elbow"></i>' : '') + tico(st === 'cursor' ? 'onaccent' : r.dot, r.elbow) + agentIcon(r.ag || CC, 13) + (r.agy ? agyBadge() : '') + '<span class="l">' + esc(r.label) + (r.live && r.live.closed ? ' <span class="cm-off">closed</span>' : '') + '</span>' +
      (r.dot === 'waiting' || r.dot === 'running' ? '<span class="m">' + pill(r.dot, r.dot === 'waiting' ? 'waiting' : 'writing', r.dot === 'waiting' ? 41 : 124, 'col/' + r.label) + '</span>' : '<span class="m cm-mono">' + esc(r.meta) + '</span>') + '</div></div>';
  }
  /* Blank workspace: the same three columns, holding only the chats made so far */
  function columnsLive(rows) {
    var c = S.col, t = rows[Math.min(S.c2, rows.length - 1)], n = rows.length;
    var h = '<div class="cm-cols"><div class="cm-colhead">' + crumb(['Clerse', 'clerse', 'Chats']) + '<div class="cm-chips2"></div></div><div class="cm-colbody">';
    h += '\u0001<div class="cm-mcol" style="width:230px"><div class="cm-hit"><div class="cm-mr ' + (c === 0 ? 'cursor' : 'current') + '" data-act="mrow" data-col="0" data-i="0">' + agentIcon('Claude Code', 14) + '<span class="l">clerse</span></div></div></div>';
    h += '\u0001<div class="cm-mcol" style="width:230px"><div class="cm-hit"><div class="cm-mr ' + (c === 1 ? 'cursor' : 'current') + '" data-act="mrow" data-col="1" data-i="0">' + ic('folder-closed', 15) + '<span class="l">Chats</span><span class="m">' + n + '</span></div></div></div>';
    h += '\u0001<div class="cm-mcol" style="width:380px">' + rows.map(function (r, i) { return thRow(r, i, c); }).join('') + '</div>';
    h += '\u0001<div class="cm-prev"><div class="pt">' + esc(t.label) + '</div><div class="tags"><span class="tag">main chat</span><span class="tag">' + (t.live && t.live.closed ? 'closed' : 'on the canvas') + '</span><span class="tag">' + esc(t.live ? t.live.state : 'idle') + '</span></div>' +
      '<div style="flex:1"></div><div class="fb">' + [['\u21b5', 'Open', 'primary'], ['c', 'On canvas', 'ghost'], ['r', 'In reader', 'ghost']].map(function (b) { return '<span class="cm-btn ' + b[2] + '" data-key="' + b[0] + '">' + kbd(b[0]) + b[1] + '</span>'; }).join('') + '</div></div></div></div>';
    var parts = h.split('\u0001'), mf = miller(S.L.mainW, [230, 230, 380], 280);
    h = parts[0] + parts.slice(1 + mf[0], 4).join('') + (mf[1] ? parts[4] : '</div></div>');
    return { current: 'Clerse', main: h, bleed: true, status: { loc: 'Chats', pos: (S.c2 + 1) + ' of ' + n, extra: '', hints: [['h l', 'out / in'], ['j k', 'move'], ['\u21b5', 'open']] } };
  }
  function columnsBlank() {
    var h = '<div class="cm-cols"><div class="cm-colhead">' + crumb(['Workspaces', 'Chats']) + '<div class="cm-chips2"></div></div><div class="cm-colbody">' +
      '<div class="cm-mcol" style="width:230px"></div><div class="cm-mcol" style="width:230px"></div><div class="cm-mcol" style="width:380px"></div>' +
      '<div class="cm-prev"><div class="pt">No chats yet</div><div class="sec">' + secHead('Attached', 0) + '</div><div class="sec">' + secHead('Branches', 0) + '</div><div style="flex:1"></div><div class="fb">' +
      '<span class="cm-btn primary" data-key="\u21b5">' + kbd('\u21b5') + 'Open</span></div></div></div></div>';
    return { current: '', main: h, bleed: true, status: { loc: 'Chats', pos: '0 items', extra: '', hints: [['h l', 'out / in'], ['j k', 'move'], ['/', 'filter']] } };
  }
  function columnsScreen() {
    var rows = colRows();
    if (S.c2 >= rows.length) S.c2 = Math.max(0, rows.length - 1);
    if (blank()) return rows.length ? columnsLive(rows) : columnsBlank();
    var c = S.col, t = rows[S.c2];
    var h = '<div class="cm-cols"><div class="cm-colhead">' + crumb(['Clerse', COL0[S.c0], 'Chats']) +
      '<div class="cm-chips2">' + chip('All chats', { icon: 'filter', dropdown: true }) + chip('Last active', { dropdown: true }) + '</div></div><div class="cm-colbody">';
    // column 0: workspaces
    h += '\u0001<div class="cm-mcol" style="width:230px">' + col0().map(function (n, i) {
      var st = c === 0 && i === S.c0 ? 'cursor' : i === S.c0 ? 'current' : '';
      return '<div class="cm-hit"><div class="cm-mr ' + st + '" data-act="mrow" data-col="0" data-i="' + i + '">' + agentIcon(COL0A[i], 14) + '<span class="l">' + esc(n) + '</span>' + (st ? agentsPop(COL0X[i]) : '') + '</div></div>';
    }).join('') + '</div>';
    // column 1: folders and files
    h += '\u0001<div class="cm-mcol" style="width:230px">' + COL1.map(function (r, i) {
      var st = c === 1 && i === S.c1 ? 'cursor' : i === S.c1 ? 'current' : '';
      var g = r[2] || (i === S.c1 && st ? 'folder-closed' : 'folder-closed');
      return (i === 4 ? '<div class="cm-rule"></div>' : '') + '<div class="cm-hit"><div class="cm-mr ' + st + '" data-act="mrow" data-col="1" data-i="' + i + '">' + ic(g, 15, st ? 'color:var(--text)' : '') +
        '<span class="l">' + esc(r[0]) + '</span><span class="m">' + esc(r[1]) + '</span></div></div>';
    }).join('') + '</div>';
    // column 2: threads
    h += '\u0001<div class="cm-mcol" style="width:380px">' + rows.map(function (r, i) { return thRow(r, i, c); }).join('') + '</div>';
    // preview
    var pq = S.pending.filter(function (p) { return p.path[1] === t.label; })[0];   /* the request this chat waits on, if any: its card decides it (click or y a n) */
    h += '\u0001<div class="cm-prev"><div class="pt">' + esc(t.label) + '</div><div class="tags">' +
      [t.elbow ? 'branch' : 'main chat', 'Claude Code', 'Opus 5.5', '12 turns'].concat(t.live && t.live.closed ? ['closed'] : []).map(function (x) { return '<span class="tag">' + x + '</span>'; }).join('') +
      '<span class="tag"><span style="color:var(--ok)">+42</span><span style="color:var(--bad)">\u22125</span></span></div>' +
      '<div class="you"><div class="k">You</div><div>Can approvals time out instead of blocking forever? Default 60 s, and let me change it.</div></div>' +
      '<div><div class="k">Claude</div><div class="cm-prose">Added <code>permission.timeout</code> to settings, clamped to 10\u2013120 s. A pending request is denied when its deadline passes, and the chat shows the countdown.</div></div>' +
      (pq ? permCard({ title: pq.q, left: pq.secs, command: pq.cmd,
        buttons: [['y', 'Allow once', 'primary'], ['a', 'Always allow clippy', 'primary'], ['n', 'Deny', 'ghost']] }) : '') +
      '<div class="sec">' + secHead('Attached', 4) + ATTACHED.map(function (f) {
        return '<div class="cm-ar">' + ic(f[0], 14, 'color:var(--hint)') + '<span class="n">' + f[1] + '</span><span class="h cm-mono">' + esc(f[2]) + '</span><span class="rt">' +
          (Array.isArray(f[3]) ? deltaHtml(f[3][0], f[3][1]) : '<span class="cm-mono" style="color:var(--hint)">' + f[3] + '</span>') + '</span></div>';
      }).join('') + '</div><div class="sec">' + secHead('Branches', 2) + BRANCHES.map(function (b) {
        return '<div class="cm-ar br">' + tico(b[0], true) + '<span class="n2">' + b[1] + '</span><span class="h2">' + b[2] + '</span><span class="rt cm-mono" style="color:var(--hint)">' + b[3] + '</span></div>';
      }).join('') + '</div><div style="flex:1"></div><div class="fb">' +
      [['\u21b5', 'Open', 'primary'], ['c', 'On canvas', 'ghost'], ['r', 'In reader', 'ghost']].map(function (b) { return '<span class="cm-btn ' + b[2] + '" data-key="' + b[0] + '">' + kbd(b[0]) + b[1] + '</span>'; }).join('') + '</div></div>';
    h += '</div></div>';
    var parts = h.split('\u0001'), mf = miller(S.L.mainW, [230, 230, 380], 280);
    h = parts[0] + parts.slice(1 + mf[0], 4).join('') + (mf[1] ? parts[4] : '</div></div>');
    var n = 0; for (var i = S.c2 + 1; i < rows.length && rows[i].elbow; i++) n++;
    return { current: 'Clerse', main: h, bleed: true, status: { loc: 'Chats', pos: (S.c2 + 1) + ' of ' + rows.length, extra: n + ' branches under cursor',
      hints: [['h l', 'out / in'], ['j k', 'move'], ['space', 'mark'], ['y', 'yank'], ['p', 'paste'], ['/', 'filter']] } };
  }
  // fit::miller: the leftmost column drops first; the preview needs 280 px.
  function miller(w, widths, prevMin) {
    var rest = function (f) { return widths.slice(f).reduce(function (a, b) { return a + b; }, 0); }, first = 0;
    while (first + 2 < widths.length && rest(first) + prevMin > w) first++;
    while (first + 1 < widths.length && rest(first) > w) first++;
    return [first, w - rest(first) >= prevMin];
  }
  // fit::table_columns: columns shrink toward their minimums, then hide in DROP order. Returns {k:'fixed'|'flex'|'hidden', w}.
  function tableFit(w, checkbox, star) {
    var design = [236 - (checkbox ? 44 : 0), 124, 78, 44, 115, null], min = [140, 90, 50, 44, 84, 128], drop = [2, 1, 5, 4], gap = 12;
    var lead = 44 + (checkbox ? 32 : 0) + (star ? 36 : 0), shown = [true, !(S.coll && !checkbox), true, false, true, true];
    function need(atMin) {
      var t = lead;
      for (var i = 0; i < 6; i++) if (shown[i]) t += gap + (atMin ? min[i] : design[i] == null ? min[i] : design[i]);
      return t;
    }
    for (var d = 0; d < drop.length; d++) { if (need(true) <= w) break; shown[drop[d]] = false; }
    var short = Math.max(0, need(false) - w);
    return design.map(function (dw, i) {
      if (!shown[i]) return { k: 'hidden' };
      if (dw == null) return { k: 'flex' };
      var cut = Math.min(short, dw - min[i]); short -= cut;
      return { k: 'fixed', w: dw - cut };
    });
  }
  function secHead(label, n) { return '<div class="cm-sech"><span>' + label + '</span><span class="n">' + n + '</span></div>'; }

  /* ---------- files (menu-3) ---------- */
  function dl(k, t) { return { k: k, t: t }; }
  function diffCard(name, meta, lines) { return { kind: 'diff', g: 'diff', name: name, meta: meta, lines: lines }; }
  function termCard(name, meta, lines) { return { kind: 'term', g: 'terminal', name: name, meta: meta, lines: lines }; }
  function noteCard(name, text) { return { kind: 'note', g: 'note', name: name, meta: 'note', text: text }; }
  var FILE_GROUPS = [
    { dot: 'waiting', label: 'Permission timeouts', cards: [
      diffCard('ipc.rs', '+38 \u221212', [dl('h', '@@ -41,7 +41,9 @@'), dl('-', 'pending: HashMap<ReqId, Tx>,'), dl('+', 'pending: HashMap<ReqId, Pending>,'), dl('+', 'timeout: Duration,'), dl(' ', 'next_id: u64,'), dl('+', 'fn sweep(&mut self, now: Instant)')]),
      diffCard('settings.rs', '+9 \u22121', [dl('h', '@@ -12,4 +12,12 @@'), dl(' ', 'pub struct Permission {'), dl('+', '  #[serde(default = "d60")]'), dl('+', '  pub timeout: u64,'), dl(' ', '}'), dl('+', 'fn d60() -> u64 { 60 }')]),
      termCard('cargo test', '14 passed', [[['$ cargo test -p clerse-daemon', 'b']], [['   Compiling clerse-daemon v0.1.0', 'd']], [['running 14 tests', 'n']],
        [['test ipc::sweep_denies ... ', 'n'], ['ok', 'ok']], [['test ipc::reply_in_time ... ', 'n'], ['ok', 'ok']], [['test result: ', 'n'], ['ok', 'ok'], ['. 14 passed', 'n']]]),
      { kind: 'pdf', g: 'filetext', name: 'design-v0.pdf', meta: '12 pages' } ] },
    { dot: 'running', label: 'Per-tool timeouts', cards: [
      diffCard('settings.rs', '+22 \u22124', [dl('h', '@@ -18,3 +18,9 @@'), dl('+', '#[serde(default)]'), dl('+', 'pub per_tool: HashMap<String, u64>,'), dl(' ', 'pub timeout: u64,'), dl('+', 'fn for_tool(&self, t: &str)')]),
      termCard('cargo test per_tool', '3 passed', [[['$ cargo test per_tool', 'b']], [['running 3 tests', 'd']], [['test bash_gets_30s ... ', 'd'], ['ok', 'ok']], [['test edit_gets_120s ... ', 'd'], ['ok', 'ok']], [['test unknown_default ... ', 'd'], ['ok', 'ok']]]),
      noteCard('Timeout table', 'Bash 30 s, Edit and Write 120 s, WebFetch 45 s. Anything else uses permission.timeout.') ] },
    { dot: 'idle', label: 'Fork primitive', cards: [
      { kind: 'diagram', g: 'workflow', name: 'Fork DAG', meta: 'diagram' },
      diffCard('branch.rs', '+64', [dl('h', '@@ -0,0 +1,64 @@'), dl('+', 'pub fn create(&self, from: NodeId)'), dl('+', '  let parent = self.node(from)?;'), dl('+', '  let id = self.child(parent)?;'), dl('+', '  self.replay_ancestors(id)')]),
      noteCard('Replay notes', 'Child gets the ancestor transcript replayed, not copied. Measured 2.4 MB for 2 chats versus 23 MB of copies.'),
      termCard('cargo bench fork', '0.4 ms per fork', [[['$ cargo bench fork', 'b']], [['fork/create  0.41 ms', 'd']], [['fork/replay  2.2 ms', 'd']], [['change: ', 'd'], ['-3.8%', 'ok'], [' (p = 0.01)', 'd']]]) ] }
  ];
  var FILE_KINDS = [['All', 23, null], ['Diffs', 9, 'diff'], ['Terminal', 6, 'terminal'], ['PDFs', 2, 'filetext'], ['Diagrams', 3, 'workflow'], ['Notes', 3, 'note']];
  var IPC_DIFF = [dl('h', '@@ -41,7 +41,9 @@ impl Bridge'), dl('-', 'pending: HashMap<ReqId, Tx>,'), dl('+', 'pending: HashMap<ReqId, Pending>,'), dl('+', 'timeout: Duration,'), dl(' ', 'next_id: u64,'), dl(' ', 'events: Sender<Event>,'), dl(' ', '}'),
    dl('h', '@@ -88,0 +90,9 @@'), dl('+', 'fn sweep(&mut self, now: Instant) {'), dl('+', '  self.pending.retain(|_, p| {'), dl('+', '    if now < p.deadline { return true }'), dl('+', '    let _ = p.tx.send(Reply::Deny);'), dl('+', '    false'), dl('+', '  });'), dl('+', '}'),
    dl('h', '@@ -131,6 +142,10 @@'), dl(' ', 'fn on_request(&mut self, r: Req) {'), dl('-', '  self.pending.insert(r.id, r.tx);'), dl('+', '  let deadline = now() + self.timeout;'), dl('+', '  self.pending.insert(r.id,'), dl('+', '    Pending { tx: r.tx, deadline });'), dl(' ', '}')];
  function nb(s) { return esc(s).replace(/ /g, '&nbsp;'); }
  function allCards() { var a = []; FILE_GROUPS.forEach(function (g) { g.cards.forEach(function (c) { a.push({ c: c, g: g }); }); }); return a; }
  function miniDiff(lines, big) {
    return lines.map(function (l) {
      var cls = { h: 'h', '+': 'a', '-': 'r', ' ': '' }[l.k];
      return '<div class="pl ' + cls + '">' + (big ? (l.k === 'h' ? '' : '<b>' + (l.k === ' ' ? '' : l.k) + '</b>') : (l.k === 'h' ? '' : l.k === ' ' ? '&nbsp;&nbsp;' : l.k + '&nbsp;')) + nb(l.t) + '</div>';
    }).join('');
  }
  function cardPreview(c) {
    if (c.kind === 'diff') return '<div class="pv diff">' + miniDiff(c.lines) + '</div>';
    if (c.kind === 'term') return '<div class="pv diff">' + c.lines.map(function (sp) {
      return '<div class="pl">' + sp.map(function (s) { return '<span class="t' + s[1] + '">' + nb(s[0]) + '</span>'; }).join('') + '</div>'; }).join('') + '</div>';
    if (c.kind === 'note') return '<div class="pv note"><b>' + esc(c.name) + '</b><p>' + esc(c.text) + '</p></div>';
    if (c.kind === 'pdf') return '<div class="pv"><div class="pdf"><i style="width:54px;height:6px;background:#6a6863"></i>' + [1, 1, .95, 1, 1, .62, 1, .72].map(function (w) { return '<i style="width:' + w * 100 + '%"></i>'; }).join('') + '</div></div>';
    return '<div class="pv"><i class="bx" style="left:17px;top:21px"></i><i class="bx" style="left:87px;top:21px"></i><i class="bx" style="left:157px;top:21px"></i><i class="jn" style="left:65px"></i><i class="jn" style="left:135px"></i><i class="bx" style="left:122px;top:74px"></i><i class="el"></i></div>';
  }
  function filesBlank() {
    var h = '<div class="cm-fhead">' + crumb(['Workspaces', 'Files']) + chip('Group by chat', { dropdown: true }) + '</div><div class="cm-chips" style="margin-top:17px">' +
      FILE_KINDS.map(function (k, i) { return chip(k[0], { on: i === 0, count: 0, icon: k[2] }); }).join('') + '</div>' + empty('No files yet', 'Files Claude edits, runs or writes show up here.', '');
    return { current: '', main: h, status: { loc: 'Files', pos: '0 items', extra: 'Grouped by chat', hints: [['h j k l', 'move'], ['\u21b5', 'open']] } };
  }
  function filesScreen() {
    if (blank()) return filesBlank();
    var all = allCards(), idx = 0;
    var h = '<div class="cm-fhead">' + crumb(['Clerse', 'clerse', 'Files']) + chip('Group by chat', { dropdown: true }) + '</div><div class="cm-chips" style="margin-top:17px">' +
      FILE_KINDS.map(function (k, i) { return chip(k[0], { on: i === 0, count: k[1], icon: k[2] }); }).join('') + '</div>';
    FILE_GROUPS.forEach(function (g) {
      h += '<div class="cm-fgroup"><div class="gh">' + tico(g.dot) + '<span class="gl">' + esc(g.label) + '</span><span class="n">' + g.cards.length + '</span></div><div class="cm-cards">';
      g.cards.forEach(function (c) {
        var cur = idx === S.fcur;
        h += '<div class="cm-fc' + (cur ? ' cur' : '') + '" data-act="fcard" data-i="' + idx + '"><div class="p">' + cardPreview(c) + '</div><div class="f">' + ic(c.g, 15, 'margin-top:1px') +
          '<div><div class="nm">' + esc(c.name) + '</div><div class="mt cm-mono">' + esc(c.meta) + '</div></div></div></div>';
        idx++;
      });
      h += '</div></div>';
    });
    var cur = all[Math.min(S.fcur, all.length - 1)];
    return { current: 'Clerse', main: h, side: filesSide(cur.c, cur.g), status: { loc: 'Files', pos: (S.fcur + 1) + ' of 23', extra: 'Grouped by chat',
      hints: [['h j k l', 'move'], ['\u21b5', 'open'], ['o', 'show in chat'], ['space', 'mark'], ['y', 'yank']] } };
  }
  function filesSide(c, g) {
    var isIpc = c.name === 'ipc.rs' && g.label === 'Permission timeouts';
    var body, title = 'Turn 7', delta = '';
    if (c.kind === 'diff') {
      body = miniDiff(isIpc ? IPC_DIFF : c.lines, true);
      var m = c.meta.split(' '); delta = deltaHtml(m[0], m[1] || '\u22120');
    } else if (c.kind === 'term') body = c.lines.map(function (sp) { return '<div class="pl">' + sp.map(function (s) { return '<span class="t' + s[1] + '">' + nb(s[0]) + '</span>'; }).join('') + '</div>'; }).join('');
    else if (c.kind === 'note') body = '<div class="pl" style="height:auto;white-space:normal;padding:4px 12px;color:var(--t2)">' + esc(c.text) + '</div>';
    else body = '<div class="pl" style="color:var(--hint)">No preview</div>';
    var det = [['Type', c.kind === 'diff' ? 'Diff' : c.kind === 'term' ? 'Terminal' : c.kind === 'pdf' ? 'PDF' : c.kind === 'note' ? 'Note' : 'Diagram'], ['Chat', g.label], ['Made in', 'Turn 7, today 10:21'], ['Also in', 'Per-tool timeouts'],
      ['Size', isIpc ? '212 lines, 3 hunks' : c.meta]];
    return '<div class="cm-sc"><div class="cm-fs-h">' + pclose() + '<div class="r">' + ic(c.g, 20, 'color:var(--t2)') + '<span class="t">' + esc(c.name) + '</span></div><div class="p cm-mono">' +
      (c.kind === 'diff' ? 'crates/daemon/src/' : '') + esc(c.name) + '</div></div><div class="cm-tabs" style="gap:22px;margin:0;padding:0 24px">' +
      ['Preview', 'Details'].map(function (t, i) { return '<div class="' + (i === S.ftab ? 'on' : '') + '" data-act="ftab" data-i="' + i + '">' + t + '</div>'; }).join('') + '</div><div class="cm-fs-b">' +
      (S.ftab === 0 ? '<div class="cm-dcard"><div class="dh">' + ic('diff', 14, 'color:var(--hint)') + '<span>' + title + '</span><i></i>' + delta + '</div><div class="db">' + body + '</div></div>' : '') +
      '<div style="margin-top:14px">' + det.map(function (k) { return '<div class="cm-kv"><span class="k">' + k[0] + '</span><span class="v">' + esc(k[1]) + '</span></div>'; }).join('') + '</div></div><div style="flex:1"></div>' +
      '<div class="cm-sc-f" style="gap:14px;padding-bottom:19px">' + btn({ key: '\u21b5', label: 'Open', style: 'primary' }) + btn({ key: 'o', label: 'Show in chat', style: 'ghost' }) + '</div></div>';
  }

  /* ---------- organize (menu-4) ---------- */
  var MOVE_TO = ['School', 'Clerse', 'Desktop', 'Career', 'Learning'];
  function orgGroups() {
    var out = [['Today', 0, 6], ['This week', 6, 11], ['Earlier', 11, 13]];
    return out.map(function (g) { return { label: g[0], rows: WORKSPACES.slice(g[1], g[2]).map(function (w, k) { return Object.assign({ i: g[1] + k }, w); }) }; });
  }
  function organizeScreen() {
    if (blank()) {
      var hb = '<div class="cm-selbar"><span class="x">' + ic('x', 15) + '</span><b>0 selected</b></div><div class="cm-ohead"><span>All workspaces</span><i>0</i></div>' + tableHead(true) + empty('Nothing to organize yet', 'Workspaces you add can be moved, starred and archived here.', 'New workspace');
      return { current: 'Home', main: hb, side: '<div class="cm-mv"><div class="t">Move 0 workspaces</div><div class="lb" style="margin-top:16px">Collections</div><div class="cm-mvrow new">' + ic('plus', 15) + '<span>New collection</span></div></div>',
        status: { loc: '0 marked', pos: 'Nothing to move', extra: '', hints: [['space', 'mark'], ['esc', 'clear']] } };
    }
    var n = Object.keys(S.marked).length;
    var h = '<div class="cm-selbar"><span class="x">' + ic('x', 15) + '</span><b>' + n + ' selected</b>' +
      '<span class="cm-btn raised" data-key="m">' + kbd('m') + 'Move to</span><span class="cm-btn ghost" data-key="s">' + kbd('s') + 'Star</span><span class="cm-btn ghost" data-key="a">' + kbd('a') + 'Archive</span>' +
      '<span class="cm-btn danger" data-key="d">' + kbd('d') + 'Move to trash</span><span class="grow"></span>' + kbd('ctrl') + '<span style="margin-left:-2px">' + kbd('a') + '</span><span class="sa">Select all</span></div>' +
      '<div class="cm-ohead"><span>All workspaces</span><i>13</i></div>' + tableHead(true);
    orgGroups().forEach(function (g) {
      h += '<div class="cm-gh"><span>' + g.label + '</span><i>' + g.rows.length + '</i></div>';
      g.rows.forEach(function (w) { h += wsRow(w, S.ocur === w.i, w.i, { checkbox: true, marked: !!S.marked[w.i] }); });
    });
    var names = Object.keys(S.marked).map(function (i) { return WORKSPACES[i]; });
    var dest = MOVE_TO[S.mv];
    var after = WORKSPACES.filter(function (w) { return w.coll === dest && !S.marked[WORKSPACES.indexOf(w)]; }).map(function (w) { return [w.name, 'already here']; })
      .concat(names.filter(function (w) { return w.coll !== dest; }).map(function (w) { return [w.name, 'moving in']; }));
    var side = '<div class="cm-mv"><div class="t">Move ' + n + ' workspace' + (n === 1 ? '' : 's') + '</div><div class="items">' +
      names.map(function (w) { return '<div>' + ic('canvas', 15, 'color:var(--hint)') + '<span>' + esc(w.name) + '</span><i>' + esc(w.coll) + '</i></div>'; }).join('') + '</div>' +
      '<div class="field">' + ic('search', 15, 'color:var(--hint)') + '<b></b><span>Filter collections</span>' + kbd('esc') + '</div><div class="lb">Collections</div>' +
      MOVE_TO.map(function (c, i) {
        var cnt = WORKSPACES.filter(function (w) { return w.coll === c; }).length;
        return '<div class="cm-mvrow' + (i === S.mv ? ' cur' : '') + '" data-act="mv" data-i="' + i + '">' + ic('folder-closed', 15) + '<span>' + c + '</span><i>' + cnt + '</i></div>';
      }).join('') + '<div class="cm-mvrow new">' + ic('plus', 15) + '<span>New collection</span></div>' +
      '<div class="lb" style="margin-top:16.5px">' + dest + ' after the move <i>' + after.length + '</i></div>' +
      after.map(function (a) { return '<div class="af">' + ic('canvas', 15, 'color:var(--hint)') + '<span>' + esc(a[0]) + '</span><i class="' + (a[1] === 'already here' ? 'h' : '') + '">' + a[1] + '</i></div>'; }).join('') +
      '<div style="flex:1"></div><div class="mf"><span class="cm-btn primary" data-act="movehere">' + kbd('\u21b5') + 'Move here</span><span class="cm-btn ghost" style="color:var(--t2)">' + kbd('tab') + 'Open folder</span></div></div>';
    return { current: 'Home', main: h, side: side, status: { loc: n + ' marked', pos: 'Moving to a collection', extra: '', hints: [['space', 'mark'], ['v', 'range'], ['m', 'move'], ['esc', 'clear']] } };
  }

  /* ---------- inbox (misc-6) ---------- */
  var PENDING = [
    { g: 'terminal', cmd: 'cargo clippy -p clerse-daemon -- -D warnings', sub: 'clerse / Permission timeouts, Claude Code', kind: 'Command', left: '0:41', q: 'Allow Claude to run this command?', path: ['clerse', 'Permission timeouts'], secs: '41 s left', frac: 41 / 60 },
    { g: 'terminal', cmd: 'valgrind --leak-check=full ./pager_test', sub: 'eecs482-p3-pager / Clock algorithm, Claude Code', kind: 'Command', left: '1:12', q: 'Allow Claude to run this command?', path: ['eecs482-p3-pager', 'Clock algorithm'], secs: '72 s left', frac: 72 / 120 },
    { g: 'diff', cmd: 'Edit ~/.config/quickshell/shell.qml', sub: 'quickshell-bar / Battery widget, Codex CLI', kind: 'Edit', left: '2:30', q: 'Allow Codex CLI to edit this file?', path: ['quickshell-bar', 'Battery widget'], secs: '150 s left', frac: 150 / 180 },
    { g: 'search', cmd: 'Fetch wiki.hyprland.org/Configuring/Binds', sub: 'dotfiles / Hypr keybinds, Claude Code', kind: 'Network', left: '4:05', q: 'Allow Claude to fetch this URL?', path: ['dotfiles', 'Hypr keybinds'], secs: '245 s left', frac: 245 / 300 }
  ];
  var DECIDED0 = [['ok', 'Allowed once', 'cargo test -p clerse-daemon', 'clerse', '10:21'], ['rule', 'Allowed by rule', 'Edit src/settings.rs', 'clerse', '10:14'],
    ['no', 'Timed out, denied', 'rm -rf target/debug', 'gpui-playground', '9:47'], ['ok', 'Allowed once', 'make test', 'eecs482-p3-pager', '9:30'],
    ['no', 'Denied', 'cargo add refinery', 'clerse', '9:02'], ['rule', 'Allowed by rule', 'git status', 'dotfiles', '8:55']];
  var EARLIER = [['ok', 'allowed once', 'cargo test -p clerse-daemon', '10:21'], ['rule', 'allowed by rule', 'Edit src/settings.rs', '10:14'], ['no', 'denied', 'cargo add refinery', '9:02']];
  var INBOX_CHIPS = [['All', null, null], ['Commands', 'terminal', 'Command'], ['Edits', 'diff', 'Edit'], ['Network', 'search', 'Network']];
  function pendingShown() { return blank() ? [] : S.pending.filter(function (p) { return !S.ifilter || p.kind === S.ifilter; }); }
  function inboxScreen() {
    var list = pendingShown();
    if (S.icur >= list.length) S.icur = Math.max(0, list.length - 1);
    var h = '<div class="cm-title" style="display:flex;align-items:center;gap:10px">Waiting on you<i class="cm-mono" style="font-style:normal;font-size:14px;color:var(--faint);font-weight:400">' + (blank() ? 0 : S.pending.length) + '</i></div>' +
      '<div class="cm-chips" style="align-items:center">' + INBOX_CHIPS.map(function (c) {
        var cnt = blank() ? 0 : c[2] ? S.pending.filter(function (p) { return p.kind === c[2]; }).length : S.pending.length;
        return chip(c[0], { on: (S.ifilter || null) === c[2], count: cnt, icon: c[1], attr: ' data-act="ichip" data-k="' + (c[2] || '') + '"' });
      }).join('') + '</div><div class="cm-lbl" style="margin:19px 0 6px">Pending</div>';
    list.forEach(function (p, i) {
      var cur = i === S.icur;
      h += '<div class="cm-hit"><div class="cm-pr' + (cur ? ' cur' : '') + '" data-act="prow" data-i="' + i + '">' + ic(p.g === 'terminal' ? 'terminal-wide' : p.g, 16) +
        '<div class="b"><div class="c cm-mono">' + esc(p.cmd) + '</div><div class="s">' + esc(p.sub) + '</div></div><span class="tl cm-mono">' + p.left + '</span></div></div>';
    });
    if (!list.length) h += empty('Nothing is waiting on you', 'Permission requests from running chats appear here.', '');
    if (!blank()) h += '<button type="button" class="cm-lbl cm-decbtn" data-act="dec" aria-expanded="' + !!S.decOpen + '" style="margin:28px 0 6px">Decided today \u00b7 ' + S.decided.length + ' <span class="ar">' + (S.decOpen ? '\u25be' : '\u25b8') + '</span></button>';
    (blank() || !S.decOpen ? [] : S.decided).forEach(function (d) {
      var c = d[0] === 'ok' ? 'var(--ok)' : d[0] === 'no' ? 'var(--bad)' : 'var(--hint)';
      h += '<div class="cm-dr">' + ic(d[0] === 'no' ? 'x' : 'check', 14, 'color:' + c) + '<span class="w" style="color:' + c + '">' + d[1] + '</span><span class="c cm-mono">' + esc(d[2]) + '</span><span class="ws">' + esc(d[3]) + '</span><span class="grow"></span><span class="tm cm-mono">' + d[4] + '</span></div>';
    });
    var p = list[S.icur];
    return { current: '', main: h, side: p ? requestSide(p) : '', sideWide: true,
      status: { loc: 'Waiting on you', pos: (list.length ? S.icur + 1 : 0) + ' of ' + list.length, extra: 'Sorted by time left', hints: [['j k', 'move'], ['y a n', 'decide'], ['\u21b5', 'open'], ['?', 'keys', 'keep']] } };
  }
  /* the full key list for Waiting on you: a small popover over the inbox, Esc or ? closes it */
  var INBOX_KEYS = [['j k', 'Move between requests'], ['y', 'Allow once'], ['a', 'Always allow'], ['n', 'Deny'], ['N', 'Deny and tell Claude why'], ['\u21b5', 'Open the thread'], ['click', 'Select a request; Decided today opens and closes'], ['esc', 'Close this list, then the inbox'], ['?', 'Show or hide this list']];
  function keysHtml() {
    return '<div class="cm-keys-wrap" data-act="keysx"><div class="cm-keys" role="dialog" aria-label="Keys for Waiting on you" data-stop="1"><div class="kt">Keys: Waiting on you</div>' + INBOX_KEYS.map(function (r) {
      return '<div class="kr"><span class="kk">' + r[0].split(' ').map(function (x) { return x === 'click' ? '<span class="cm-kbd w">click</span>' : kbd(x); }).join('') + '</span><span>' + esc(r[1]) + '</span></div>'; }).join('') + '</div></div>';
  }
  function requestSide(p) {
    var first = p === PENDING[0];
    var h = '<div class="cm-rq"><div class="top"><div class="cr">' + ic('canvas', 16, 'color:var(--hint)') + p.path.map(function (x, i) { return (i ? '<span class="sl">/</span>' : '') + '<span>' + esc(x) + '</span>'; }).join('') +
      '</div><span class="cm-mono" style="font-size:12px;color:var(--accent-text)">' + p.secs + '</span></div><div class="q">' + p.q + '</div><div class="bar"><i style="width:' + (p.frac * 100) + '%"></i></div>' +
      '<div class="cmd cm-mono">' + esc(p.cmd) + '</div><div class="lb" style="margin:19.5px 0 7px">Claude said</div><div class="cm-prose" style="color:#dad9d5">' +
      (first ? 'Added <code>permission.timeout</code> to settings, clamped to 10\u2013120 s. Pending requests are denied when the deadline passes. I\'d like to run clippy before finishing.' :
        'I need this to finish the step I am on. Nothing else has changed since you last looked.') + '</div>';
    if (first) h += '<div class="sec">' + '<div class="cm-head">Changes in this chat <span class="n">2</span><span class="u cm-mono">files</span></div>' +
      [['crates/daemon/src/ipc.rs', '+38', '\u221212'], ['crates/daemon/src/settings.rs', '+9', '\u22121']].map(function (f) {
        return '<div class="cm-cf">' + ic('diff', 15, 'color:var(--hint)') + '<span>' + f[0] + '</span><i></i>' + deltaHtml(f[1], f[2], 'sm') + '</div>'; }).join('') + '</div>';
    h += '<div class="lb" style="margin:17px 0 6px">Rules</div>' + [['check', first ? '<code>cargo test</code> is always allowed in clerse' : 'Allowed once per request here'], ['info', first ? 'No rule for <code>cargo clippy</code> yet' : 'No rule for this yet'], ['clock', 'Denied automatically at 60 s, the default timeout']].map(function (r) {
      return '<div class="cm-rule2">' + ic(r[0], 12, 'color:var(--hint)') + '<span>' + r[1] + '</span></div>'; }).join('');
    h += '<div class="bts"><div>' + [['y', 'Allow once', 'primary'], ['a', first ? 'Always allow cargo clippy' : 'Always allow', 'primary'], ['n', 'Deny', 'ghost']].map(function (b) { return '<span class="cm-btn ' + b[2] + '" data-act="decide" data-key="' + b[0] + '">' + kbd(b[0]) + b[1] + '</span>'; }).join('') + '</div><div>' +
      [['N', 'Deny and tell Claude why', 'ghost'], ['\u21b5', 'Open thread', 'ghost']].map(function (b) { return '<span class="cm-btn ' + b[2] + '" data-act="' + (b[0] === 'N' ? 'decide' : 'openthread') + '" data-key="' + b[0] + '">' + kbd(b[0]) + b[1] + '</span>'; }).join('') + '</div></div>';
    if (first) h += '<div class="lb" style="margin:23.5px 0 6px;display:flex;gap:8px;align-items:baseline">Earlier in this chat <i class="cm-mono" style="font-style:normal;font-size:10.5px;color:var(--faint)">3</i></div>' + EARLIER.map(function (d) {
      return '<div class="cm-er">' + ic(d[0] === 'no' ? 'x' : 'check', 14, 'color:var(--hint)') + '<span class="c cm-mono">' + d[2] + '</span><span class="w">' + d[1] + '</span><i></i><span class="tm cm-mono">' + d[3] + '</span></div>'; }).join('');
    return h + '</div>';
  }
  /* ---------- settings sheet (misc-7) ---------- */
  var SET_NAV = [['sun', 'General'], ['message', 'Agents and models'], ['alert', 'Permissions'], ['list', 'Keybinds'], ['workflow', 'Canvas'], ['server', 'Daemon'], ['panel', 'Appearance'], ['info', 'About']];
  var WHEN = ['Deny and keep going', 'Deny and stop the turn', 'Ask again'];
  var TOOLS = [['Bash', '30 s'], ['Edit', '120 s'], ['Write', '120 s'], ['WebFetch', '45 s']];
  var RULES = [['cargo test', 'clerse'], ['make test', 'eecs482-p3-pager'], ['git status', 'all workspaces'], ['Edit src/**', 'clerse']];
  var TOGGLES = ['Ask before edits outside the workspace', 'Ask before network access', 'Show waiting requests on the desktop bar', 'Deny pending requests when the daemon restarts'];
  function pairs(label, rows, add) {
    return '<div class="cm-pairs"><div class="lb">' + label + '</div><div class="cm-scard">' + rows.map(function (r) {
      return '<div class="pr"><span class="cm-mono">' + esc(r[0]) + '</span><span class="' + (/ s$/.test(r[1]) ? 'cm-mono mo' : 'dm') + '">' + esc(r[1]) + '</span></div>'; }).join('') +
      '<div class="pr add">' + ic('plus', 14) + '<span>' + add + '</span></div></div></div>';
  }
  function settingsSheet() {
    var st = S.set, f = (st.timeout - 10) / 110;
    var left = '<div class="cm-sl"><div class="sf">' + ic('search', 15, 'color:var(--hint)') + '<span>Search settings</span></div>' + SET_NAV.map(function (n, i) {
      return '<div class="cm-hit"><div class="sn' + (i === st.sec ? ' cur' : '') + '" data-act="snav" data-i="' + i + '">' + ic(n[0], 15) + '<span>' + n[1] + '</span></div></div>'; }).join('') + '</div>';
    var body = '<div class="cm-sb"><div class="st">' + SET_NAV[st.sec][1] + '</div><div class="ss">How long Claude waits for you, and what it can do without asking.</div>';
    if (st.sec === 5) body += '<div class="cm-scard" style="margin-top:22px">' + [['Status', 'Running'], ['Workspaces and chats', blank() ? '0 workspaces, 0 chats' : '13 workspaces, 81 chats'], ['Socket', '$XDG_RUNTIME_DIR/clerse/clerse.sock'], ['Data', '~/.local/share/clerse']].map(function (r, i, a) {
      return '<div class="srow' + (i === a.length - 1 ? ' last' : '') + '"><div class="a">' + r[0] + '</div><span class="cm-mono" style="font-size:12.5px;color:var(--t2)">' + r[1] + '</span></div>'; }).join('') + '</div>';
    else if (st.sec !== 2) body += '<div style="margin-top:22px;font-size:13px;color:var(--hint)">Nothing to set yet</div>';
    else {
      body += '<div class="cm-scard" style="margin-top:22px"><div class="srow' + (st.row === 0 ? ' focus' : '') + '"><div><div class="a">Approval timeout</div><div class="b">A pending request is denied when time runs out. 10 to 120 s.</div></div>' +
        '<div class="ctl"><div class="slider" data-act="slider"><i class="tr"><i style="width:' + f * 100 + '%"></i></i><i class="th" style="left:calc((100% - 16px) * ' + f + ')"></i></div><span class="cm-mono v">' + st.timeout + ' s</span></div></div>' +
        '<div class="srow' + (st.row === 1 ? ' focus' : '') + ' last"><div><div class="a">When the timeout passes</div><div class="b">What Claude is told about the request.</div></div><div class="cm-popwrap">' +
        chip(WHEN[st.when], { dropdown: true, attr: ' data-act="whenopen"' }) + (st.whenOpen ? '<div class="cm-pop" style="right:0;left:auto;width:200px;margin-top:4px">' + WHEN.map(function (w, i) {
          return '<div class="' + (i === st.when ? 'cur' : '') + '" data-act="whenpick" data-i="' + i + '">' + w + '</div>'; }).join('') + '</div>' : '') + '</div></div></div>' +
        '<div class="cm-pairrow">' + pairs('Per-tool timeouts', TOOLS, 'Add a tool') + pairs('Always allow', RULES, 'Add a rule') + '</div>' +
        '<div class="cm-scard cm-tgs">' + TOGGLES.map(function (t, i) {
          return '<div class="tg" data-act="toggle" data-i="' + i + '"><span>' + t + '</span><i class="cm-tog' + (st.toggles[i] ? ' on' : '') + '"><b></b></i></div>'; }).join('') + '</div>';
    }
    body += '</div><div class="cm-sfoot"><div><span>Saved to</span> <span class="cm-mono">~/.config/clerse/settings.toml</span></div><div class="hs">' +
      [['j k', 'move'], ['h l', 'change'], ['esc', 'close']].map(function (h) { return '<div class="h"><i>' + h[0].split(' ').map(kbd).join('') + '</i><span>' + h[1] + '</span></div>'; }).join('') + '</div></div>';
    return '<div class="cm-sheet" data-stop="1">' + (S.L.vw - 48 >= 900 ? left : '') + '<div class="cm-sr2">' + body + '</div></div>';
  }

  /* ---------- command palette (misc-5) ---------- */
  var COMMANDS = [
    ['Chat', 'branch', 'Branch from this message', 'starts a new window beside it', ['ctrl', 'b'], 'close'],
    ['Chat', 'branch', 'Branch from an earlier turn', 'pick a turn', [], 'close'],
    ['Chat', 'down', 'Park branch: Restart safety', 'folds it into Parked', ['p'], 'close'],
    ['Chat', 'workflow', 'Open branch map', '2 chats', ['g', 'b'], 'close'],
    ['Chat', 'x', 'Cancel the running turn', '', ['ctrl', 'c'], 'close'],
    ['Attach', 'tree', 'Browse files and attach', 'opens the file tree', ['a'], 'close'],
    ['Attach', 'filetext', 'Attach PDF from browser downloads', '', [], 'close'],
    ['Claude Code', 'terminal', '/review branch changes', 'slash command', [], 'close'],
    ['Claude Code', 'refresh', 'Rerun last command in a new branch', 'cargo test', [], 'close'],
    ['Model', 'sun', 'Switch model for this branch', 'Opus 5.5', ['ctrl', 'm'], 'close'],
    ['Go to', 'home', 'Home', '', [], 'home'], ['Go to', 'workflow', 'Chats', '', [], 'columns'], ['Go to', 'diff', 'Files', '', [], 'files'], ['Go to', 'alert', 'Waiting on you', '', [], 'inbox'],
    ['Settings', 'sun', 'Open settings', '', [], 'settings'], ['Settings', 'clock', 'Approval timeout', '', [], 'settings'], ['Settings', 'sun', 'Switch model (global)', '', ['ctrl', 'm'], 'settings']
  ];
  var PAL_ICON = { branch: 'git-branch-3', workflow: 'flow', tree: 'list-tree', filetext: 'file-lines', terminal: 'terminal-wide', refresh: 'rotate-cw' };
  function palFound() {
    var q = S.pal.text.toLowerCase();
    return COMMANDS.map(function (c) { var at = q ? c[2].toLowerCase().indexOf(q) : -1; return { c: c, at: at }; }).filter(function (m) { return !q || m.at >= 0; });
  }
  function palRows() {
    var found = palFound(), h = '', last = '';
    if (S.pal.row >= found.length) S.pal.row = Math.max(0, found.length - 1);
    found.forEach(function (m, i) {
      var c = m.c, cur = i === S.pal.row, q = S.pal.text.length;
      if (c[0] !== last) { h += '<div class="gl">' + c[0] + '</div>'; last = c[0]; }
      var label = m.at >= 0 && q ? esc(c[2].slice(0, m.at)) + '<b>' + esc(c[2].slice(m.at, m.at + q)) + '</b>' + esc(c[2].slice(m.at + q)) : esc(c[2]);
      h += '<div class="pr' + (cur ? ' cur' : '') + '" data-act="prun" data-i="' + i + '">' + ic(PAL_ICON[c[1]] || c[1], 14) + '<span class="lb">' + label + '</span>' +
        (c[3] ? '<span class="hn">' + esc(c[3]) + '</span>' : '') + '<span class="grow"></span><span class="ks">' + c[4].map(kbd).join('') + '</span></div>';
    });
    return { html: h || '<div class="gl">No matches</div>', n: found.length };
  }
  function palPos() {
    var L = S.L, cl = L.icons ? 68 : 240, bw = Math.min(560, L.mainW), bl = cl + (L.mainW - bw) / 2, w = Math.min(Math.max(bw, 640), L.mainW), left = Math.min(bl, cl + L.mainW - w);
    return ' style="left:' + left + 'px;width:' + w + 'px"';
  }
  function paletteHtml() {
    var r = palRows();
    return '<div class="cm-pal' + (S.palOnly ? '' : ' drop') + '" data-stop="1"' + (S.palOnly ? '' : palPos()) + '><div class="in"><span class="ch">' + ic('message-square', 13) + 'Permission timeouts, turn 12</span><div class="ti"><input class="cm-pinput" value="' + esc(S.pal.text) + '" spellcheck="false" autocomplete="off"></div>' + kbd('esc') + '</div>' +
      '<div class="rows cm-scroll">' + r.html + '</div><div class="ft"><div class="hs"><div class="h">' + kbd('\u21b5') + '<span>run</span></div><div class="h">' + kbd('tab') + '<span>more options</span></div><div class="h">' + kbd('ctrl k') + '<span>search everything</span></div></div><span class="mc">' + r.n + ' matches</span></div></div>';
  }
  /* Settings and the inbox are popups: a rounded sheet over a dim backdrop (over the canvas alone, or over the menu). */
  function inboxSheet() {
    var sc = inboxScreen();
    return '<div class="cm-sheet ib" data-stop="1"><div class="ib-body"><div class="ib-l cm-scroll">' + sc.main + '</div>' + (S.L.vw - 48 >= 900 ? '<div class="ib-r cm-scroll">' + (sc.side || empty('No request selected', '', '')) + '</div>' : '') + '</div>' + status(sc.status) + '</div>';
  }
  function sheetHtml() { return '<div class="cm-sheet-wrap" data-act="scrim">' + (S.overlay === 'inbox' ? inboxSheet() : settingsSheet()) + '</div>'; }
  function dismissOverlay() { if (S.only) close(); else { S.overlay = null; render(); } }
  function palRefresh() { var r = palRows(), el = root.querySelector('.cm-pal'); el.querySelector('.rows').innerHTML = r.html; el.querySelector('.mc').textContent = r.n + (r.n === 1 ? ' match' : ' matches'); }
  function palRun(i) {
    var found = palFound(), m = found[i === undefined ? S.pal.row : i];
    if (!m) return;
    var to = m.c[5];
    S.pal.open = false;
    if (S.palOnly) { S.palOnly = false; if (to === 'close') return close(); }
    if (to === 'settings') { S.overlay = 'settings'; return render(); }
    if (to === 'inbox') return go('inbox');
    if (to !== 'close') return go(to);
    render();
  }
  function palOpen(text) {
    S.pal = { text: text || '', row: 0, open: true };
    render();
    var inp = root.querySelector('.cm-pinput'); if (inp) { inp.focus(); inp.setSelectionRange(inp.value.length, inp.value.length); }
  }

  /* ---------- render + events ---------- */
  var SCREENS = { home: homeScreen, columns: columnsScreen, files: filesScreen, organize: organizeScreen, inbox: inboxScreen };
  // fit::menu: the sidebar shows icons under 960 px; the side card needs the main card to keep 560 px.
  function layout() {
    var w = root.clientWidth || window.innerWidth, icons = w < 960 || !S.showSb, sbw = icons ? 68 : 240;
    var want = S.overlay || S.only ? 0 : ({ home: blank() ? 0 : 352, files: blank() ? 0 : 352, organize: 352 }[S.screen] || 0);
    var withSide = want ? w - sbw - want - 28 : 0, side = want && S.showSide && withSide >= 560, strip = want && !S.showSide && w - sbw - 56 >= 560;
    S.L = { icons: icons, side: !!side, mainW: side ? withSide : w - sbw - (strip ? 56 : 16), strip: !!strip, vw: w, forced: w < 960 };
  }
  /* Collapse animations: the live element transitions first, the state change and re-render follow. */
  var EASE = 'cubic-bezier(.4,0,.2,1)', DUR = 280, busy = false;
  function still() { return !window.matchMedia || window.matchMedia('(prefers-reduced-motion: reduce)').matches; }
  function toggleSb() {
    if (busy || S.L.forced) { if (!S.L.forced) return; }
    var on = !S.showSb, sb = root.querySelector('.cm-sidebar'), br = root.querySelector('.cm-brand'), se = root.querySelector('.cm-search');
    var fin = function () { S.showSb = on; lsSet('sidebar', on); render(); busy = false; };
    if (still() || !sb || S.L.forced) { busy = false; return fin(); }
    busy = true;
    var t = 'width ' + DUR + 'ms ' + EASE;
    if (!on) {   /* collapse: switch to the icon layout at once, then shrink from the wide width (labels never linger) */
      S.showSb = false; lsSet('sidebar', false); render();
      sb = root.querySelector('.cm-sidebar'); br = root.querySelector('.cm-brand');
      sb.style.width = '240px'; br.style.width = '240px'; sb.offsetWidth;
      sb.style.transition = t; br.style.transition = t; sb.style.width = '68px'; br.style.width = '68px';
      setTimeout(function () { busy = false; var q = root.querySelector('.cm-sidebar'), b2 = root.querySelector('.cm-brand'); if (q) q.style.cssText = ''; if (b2) b2.style.transition = ''; }, DUR + 20);
    } else {     /* expand: render the wide layout, then grow from the icon width */
      S.showSb = true; lsSet('sidebar', true); render();
      sb = root.querySelector('.cm-sidebar'); br = root.querySelector('.cm-brand'); se = root.querySelector('.cm-search');
      sb.classList.add('anim', 'exp'); sb.style.width = '68px'; br.style.width = '68px';
      sb.offsetWidth; sb.style.transition = t; br.style.transition = t;
      sb.style.width = '240px'; br.style.width = '240px';
      setTimeout(function () { busy = false; if (root.querySelector('.cm-sidebar')) { var q = root.querySelector('.cm-sidebar'); q.classList.remove('anim', 'exp'); q.style.cssText = ''; } }, DUR + 20);
    }
  }
  function toggleSide() {
    if (busy) return;
    var on = !S.showSide, side = root.querySelector('.cm-side');
    var fin = function () { S.showSide = on; lsSet('details', on); render(); busy = false; };
    if (still()) return fin();
    var t = 'width ' + DUR + 'ms ' + EASE + ', margin-left ' + DUR + 'ms ' + EASE + ', opacity ' + DUR + 'ms ' + EASE;
    busy = true;
    if (!on && side) {
      side.style.overflow = 'hidden'; side.style.transition = t; side.offsetWidth;
      side.style.width = '40px'; side.style.marginLeft = '8px'; side.style.marginRight = '8px';
      [].forEach.call(side.children, function (c) { c.style.transition = 'opacity 110ms linear'; c.style.opacity = '0'; });
      var cl = root.querySelector('.cm-ctl'); if (cl) { cl.style.transition = 'width ' + DUR + 'ms ' + EASE; cl.offsetWidth; cl.style.width = '56px'; }
      setTimeout(fin, DUR);
    } else {
      S.showSide = true; lsSet('details', true); render();
      side = root.querySelector('.cm-side'); if (!side) { busy = false; return; }
      var w = side.offsetWidth; side.style.overflow = 'hidden'; side.style.width = '40px'; side.style.marginLeft = '8px'; side.style.marginRight = '8px';
      [].forEach.call(side.children, function (c) { c.style.opacity = '0'; }); side.offsetWidth;
      side.style.transition = t; side.style.width = w + 'px'; side.style.marginLeft = '12px'; side.style.marginRight = '16px';
      [].forEach.call(side.children, function (c) { c.style.transition = 'opacity 140ms linear ' + (DUR - 120) + 'ms'; c.style.opacity = '1'; });
      var cl = root.querySelector('.cm-ctl'); if (cl) { cl.style.width = '56px'; cl.offsetWidth; cl.style.transition = 'width ' + DUR + 'ms ' + EASE; cl.style.width = '380px'; }
      setTimeout(function () { busy = false; if (side) side.style.cssText = side.style.cssText.replace(/(transition|width|margin-left|opacity)[^;]*;?/g, ''); render(); }, DUR + 20);
    }
  }
  /* ---------- undo: the Hub's own stack (the canvas has another). u undoes, ctrl+r redoes; today star and collection move are in it, archive / trash / rename plug in the same way ---------- */
  var HU = { st: [], rd: [] };
  function hubPush(t, u, r) { HU.st.push({ t: t, u: u, r: r }); HU.rd.length = 0; if (HU.st.length > 60) HU.st.shift(); }
  function hubRun(from, to, verb) {
    var e = from.pop();
    if (!e) S.toast = 'Nothing to ' + verb;
    else { (verb === 'undo' ? e.u : e.r)(); to.push(e); S.toast = (verb === 'undo' ? 'Undid: ' : 'Redid: ') + e.t; }
    clearTimeout(S.toastT); S.toastT = setTimeout(function () { S.toast = null; var t = root && root.querySelector('.cm-toast'); if (t) t.remove(); }, 2200);
    render();
  }
  function toggleStar(i, rec) { var w = WORKSPACES[i]; w.star = !w.star; if (rec !== false) hubPush((w.star ? 'star ' : 'unstar ') + w.name, function () { toggleStar(i, false); }, function () { toggleStar(i, false); }); }
  function render() {
    if (!root) return;
    layout();
    var scrollTop = root.querySelector('.cm-inner');
    scrollTop = scrollTop ? scrollTop.scrollTop : 0;
    var html;
    var palWrap = S.pal && S.pal.open ? '<div class="cm-pal-wrap" data-act="scrim">' + paletteHtml() + '</div>' : '';
    if (S.palOnly) {
      root.className = 'cm-root cm-palette-only';
      html = palWrap;
    } else if (S.only) {
      root.className = 'cm-root cm-palette-only';
      html = sheetHtml() + palWrap;
    } else {
      var sc = (SCREENS[S.screen] || homeScreen)();
      root.className = 'cm-root';
      html = frame(sc);
      if (S.overlay) html += '<div class="cm-scrim" data-act="scrim"></div>' + sheetHtml();
      if (palWrap) html += (S.overlay ? '' : '<div class="cm-scrim" data-act="scrim"></div>') + palWrap;
    }
    if (S.keys && !S.palOnly && !(S.overlay === 'settings') && (S.overlay === 'inbox' || S.screen === 'inbox')) html += keysHtml(); else S.keys = false;
    if (S.toast) html += '<div class="cm-toast" role="status">' + esc(S.toast) + '</div>';
    root.innerHTML = html;
    S.starPop = null;
    var inner = root.querySelector('.cm-inner');
    if (inner) inner.scrollTop = scrollTop;
    var cur = root.querySelector('.cm-tr.cur, .cm-fc.cur, .cm-mr.cursor, .cm-pr.cur');
    if (cur && inner) {
      var a = cur.getBoundingClientRect(), b = inner.getBoundingClientRect();
      if (a.bottom > b.bottom) inner.scrollTop += a.bottom - b.bottom + 12; else if (a.top < b.top) inner.scrollTop -= b.top - a.top + 12;
    }
    var colscroll = root.querySelector('.cm-mcol:nth-child(' + (S.col + 1) + ') .cursor');
    if (colscroll) colscroll.scrollIntoView({ block: 'nearest' });
    if (S.pal && S.pal.open) { var inp = root.querySelector('.cm-pinput'); if (inp) inp.focus(); }
  }
  function go(screen) {
    S.pop = null; S.search = null;
    if (screen === 'inbox') { S.overlay = 'inbox'; S.icur = 0; S.ifilter = null; return render(); }
    var prevScreen = S.screen;
    S.screen = screen; S.cur = 0; S.overlay = null; S.only = null;
    if (screen === 'columns') { S.col = 2; S.c2 = 0; S.c1 = 0; S.c0 = 0; }
    if (screen === 'files') { S.fcur = 0; if (prevScreen !== 'files') S.filesBack = prevScreen; }
    render();
  }
  function navTo(id) {
    S.filters = [0, 0]; S.coll = null; S.list = 'home';
    if (id === 'inbox') return go('inbox');
    if (TITLES[id]) S.list = id;
    if (id.indexOf('c:') === 0) S.coll = id.slice(2);
    go('home');
  }
  function addCollection(name) {
    name = (name || '').trim();
    S.addColl = null;
    if (name && collNames().indexOf(name) < 0) { S.newColls.push(name); }
    render();
  }
  function decide(k, cmd) {
    var list = pendingShown(), p = cmd ? S.pending.filter(function (q) { return q.cmd === cmd; })[0] : list[S.icur];
    if (!p) return;
    var now = new Date(), t = now.getHours() + ':' + ('0' + now.getMinutes()).slice(-2);
    var v = { y: ['ok', 'Allowed once'], a: ['rule', 'Allowed by rule'], n: ['no', 'Denied'], N: ['no', 'Denied'] }[k];
    S.decided.unshift([v[0], v[1], p.cmd, p.path[0], t]);
    S.pending.splice(S.pending.indexOf(p), 1);
    emitPending();
  }
  function moveHere() {
    var dest = MOVE_TO[S.mv];
    var was = {}, ids = Object.keys(S.marked); ids.forEach(function (i) { was[i] = WORKSPACES[i].coll; WORKSPACES[i].coll = dest; });
    hubPush('move ' + ids.length + ' to ' + dest, function () { ids.forEach(function (i) { WORKSPACES[i].coll = was[i]; }); }, function () { ids.forEach(function (i) { WORKSPACES[i].coll = dest; }); });
    S.marked = {}; go('home');
  }
  function onClick(e) {
    if (e.target.closest('.cm-tgl')) return toggleSb();
    if (e.target.closest('.cm-brand') && !S.palOnly && !S.only) { close(); return; } /* the logo goes back to the canvas */
    var hadMenu = S.newMenu && !e.target.closest('[data-act=new],[data-act=newitem]');
    if (hadMenu) S.newMenu = false;
    var el = e.target.closest('[data-act],[data-key],[data-stop]');
    if (!el || !root.contains(el)) { if (S.pop || hadMenu) { S.pop = null; render(); } return; }
    if (el.dataset.stop && !el.dataset.act) return;
    var a = el.dataset.act, i = +el.dataset.i;
    if (!a && el.dataset.key) return key(el.dataset.key === '\u21b5' ? 'Enter' : el.dataset.key);
    if (a === 'dec') { S.decOpen = !S.decOpen; return render(); }
    if (a === 'keys') { S.keys = !S.keys; return render(); }
    if (a === 'keysx') { if (e.target === el) { S.keys = false; render(); } return; }
    if (a === 'scrim') { if (e.target !== el) return; if (S.palOnly) return close(); if (S.pal && S.pal.open) { S.pal.open = false; return render(); } return dismissOverlay(); }
    if (S.pop && a !== 'pick' && a !== 'filter') S.pop = null;
    if (a === 'row') { if (S.cur === i) openCur(); else { S.cur = i; render(); } }
    else if (a === 'tab') { S.tab = i; render(); }
    else if (a === 'sort') { if (S.sort === i) S.asc = !S.asc; else { S.sort = i; S.asc = i !== 4; } render(); }
    else if (a === 'filter') { S.pop = S.pop && S.pop.i === i ? null : { i: i, c: S.filters[i] }; render(); }
    else if (a === 'pick') { S.filters[i] = +el.dataset.j; S.pop = null; S.cur = 0; render(); }
    else if (a === 'nav') navTo(el.dataset.id);
    else if (a === 'live') { var on = S.filters[0] === 2 && S.screen === 'home'; S.filters[0] = on ? 0 : 2; S.list = 'home'; S.coll = null; S.screen = 'home'; S.cur = 0; S.overlay = null; render(); }
    else if (a === 'detailstoggle') toggleSide();
    else if (a === 'canvas') close();
    else if (a === 'pcard') { if (typeof onOpenThread === 'function') onOpenThread(el.dataset.name, 'open'); close(); }
    else if (a === 'picks') { setPicks(!S.picks); render(); }
    else if (a === 'new') { S.newMenu = !S.newMenu; render(); }
    else if (a === 'newitem') {
      var k2 = el.dataset.k; S.newMenu = false;
      if (k2 === 'collection') { S.addColl = ''; render(); var ci = root.querySelector('.cm-cinput'); if (ci) ci.focus(); }
      else { var hk = k2 === 'chat' ? onNewChat : onNewWorkspace; if (typeof hk === 'function') hk(); close(); }
    }
    else if (a === 'addcoll') { S.addColl = ''; render(); var ci2 = root.querySelector('.cm-cinput'); if (ci2) ci2.focus(); }
    else if (a === 'daemon') { S.set.sec = 5; S.overlay = 'settings'; render(); }
    else if (a === 'star') { toggleStar(i); S.starPop = i; render(); }
    else if (a === 'settings') { S.overlay = 'settings'; render(); }
    else if (a === 'search') palOpen('');
    else if (a === 'view') go(['home', 'files', 'columns'][i]);
    else if (a === 'mrow') {
      var col = +el.dataset.col;
      if (col === S.col && ((col === 0 && i === S.c0) || (col === 1 && i === S.c1) || (col === 2 && i === S.c2))) return key('Enter');
      S.col = col; if (col === 0) S.c0 = i; else if (col === 1) S.c1 = Math.min(i, 1); else S.c2 = i; render();
    }
    else if (a === 'fcard') { if (S.fcur === i) openCur(); else { S.fcur = i; render(); } }
    else if (a === 'ftab') { S.ftab = i; render(); }
    else if (a === 'mv') { S.mv = i; render(); }
    else if (a === 'movehere') moveHere();
    else if (a === 'prow') { S.icur = i; render(); }
    else if (a === 'ichip') { S.ifilter = el.dataset.k || null; S.icur = 0; render(); }
    else if (a === 'decide') { decide(el.dataset.key, el.dataset.cmd); render(); }
    else if (a === 'openthread') openCur();
    else if (a === 'snav') { S.set.sec = i; render(); }
    else if (a === 'whenopen') { S.set.whenOpen = !S.set.whenOpen; render(); }
    else if (a === 'whenpick') { S.set.when = i; S.set.whenOpen = false; render(); }
    else if (a === 'toggle') { S.set.toggles[i] = !S.set.toggles[i]; render(); }
    else if (a === 'slider') sliderTo(e, el);
    else if (a === 'prun') palRun(i);
    else if (el.dataset.key) key(el.dataset.key === '\u21b5' ? 'Enter' : el.dataset.key);
  }
  function sliderTo(e, el) {
    var r = el.getBoundingClientRect(), f = Math.max(0, Math.min(1, (e.clientX - r.left - 8) / (r.width - 16)));
    S.set.timeout = Math.round(10 + f * 110); render();
  }
  function onDown(e) {
    var el = e.target.closest('[data-act="slider"]');
    if (!el || !root.contains(el)) return;
    sliderTo(e, el);
    var move = function (ev) { sliderTo(ev, root.querySelector('[data-act="slider"]')); };
    var up = function () { document.removeEventListener('mousemove', move); document.removeEventListener('mouseup', up); };
    document.addEventListener('mousemove', move); document.addEventListener('mouseup', up);
  }
  /* Collapsed sidebar: one overlay pill follows the hovered / focused item (it never clips with the list's scroll). */
  var extEl = null, extNav = null, extTimer = 0;
  function extHide() { clearTimeout(extTimer); extTimer = setTimeout(function () { if (extEl) extEl.classList.remove('show'); if (extNav) extNav.classList.remove('hov'); extNav = null; }, 80); }
  function extShow(nav) {
    clearTimeout(extTimer);
    var xt = nav.querySelector('.xt'); if (!xt) return;
    if (!extEl) {
      extEl = document.createElement('div'); extEl.className = 'cm-ext'; extEl.innerHTML = '<div class="xin"></div>';
      extEl.addEventListener('mouseenter', function () { clearTimeout(extTimer); }); extEl.addEventListener('mouseleave', extHide);
      extEl.addEventListener('click', function () { if (extNav) extNav.click(); });
    }
    if (!extEl.parentNode) root.appendChild(extEl);
    if (extNav === nav && extEl.classList.contains('show')) return;
    var was = extEl.classList.contains('show'), inn = extEl.firstChild, instant = still();
    if (extNav && extNav !== nav) extNav.classList.remove('hov');
    extNav = nav; nav.classList.add('hov');
    var r = nav.getBoundingClientRect(), sbr = nav.closest('.cm-sidebar').getBoundingClientRect(), top = r.top + r.height / 2 - 26;
    var w0 = extEl.offsetWidth;
    inn.innerHTML = xt.innerHTML; extEl.style.width = 'auto';
    var w1 = extEl.offsetWidth;
    extEl.style.left = sbr.right + 'px';
    if (was && !instant) {                       /* glide to the new item: top and width ease, the label cross-fades */
      extEl.style.width = w0 + 'px'; void extEl.offsetWidth;
      extEl.style.top = top + 'px'; extEl.style.width = w1 + 'px';
      if (inn.animate) inn.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: 'ease-out' });
    } else {                                     /* open: place, then grow outward */
      extEl.classList.add('nomove'); extEl.style.top = top + 'px'; extEl.style.width = w1 + 'px'; void extEl.offsetWidth; extEl.classList.remove('nomove');
      void extEl.offsetWidth; extEl.classList.add('show');
    }
  }
  function onExtOver(e) {
    var n = e.target.closest && e.target.closest('.cm-sidebar.ic .cm-nav');
    if (n) extShow(n); else if (extNav && !(e.target.closest && e.target.closest('.cm-ext'))) extHide();
  }
  function onHover(e) {
    onExtOver(e);
    var el = e.target.closest('.cm-pal .pr');
    if (!el || !S.pal || !S.pal.open) return;
    var i = +el.dataset.i;
    if (i !== S.pal.row) { S.pal.row = i; palRefresh(); }
  }
  function onInput(e) {
    if (e.target.classList.contains('cm-pinput')) { S.pal.text = e.target.value; S.pal.row = 0; palRefresh(); }
    else if (e.target.classList.contains('cm-sinput')) { S.search = e.target.value; var p = e.target.selectionStart; render(); var n = root.querySelector('.cm-sinput'); n.focus(); n.setSelectionRange(p, p); }
  }

  /* One key press, as menu_live::key: j/k move, h/l columns, Enter open, Esc back, ctrl-k palette. */
  function key(k) {
    var sc = S.overlay === 'inbox' ? 'inbox' : S.screen;
    if (S.keys) { if (k === 'Escape' || k === '?') { S.keys = false; render(); } return; }   /* the key list is modal: only Esc or ? */
    if (k === '?' && sc === 'inbox') { S.keys = true; return render(); }
    if (S.overlay === 'settings') return setKey(k);
    if (S.pop) {
      var n = FILTERS[S.pop.i][1].length;
      if (k === 'j' || k === 'ArrowDown') S.pop.c = Math.min(n - 1, S.pop.c + 1);
      else if (k === 'k' || k === 'ArrowUp') S.pop.c = Math.max(0, S.pop.c - 1);
      else if (k === 'Enter') { S.filters[S.pop.i] = S.pop.c; S.pop = null; S.cur = 0; }
      else if (k === 'Escape') S.pop = null;
      return render();
    }
    if (k === 'i' && ['home', 'files', 'organize'].indexOf(sc) >= 0) { return toggleSide(); }
    if (k === 'b') return toggleSb();
    var dn = k === 'j' || k === 'ArrowDown', up = k === 'k' || k === 'ArrowUp';
    if (k === 'Escape' && S.newMenu) { S.newMenu = false; return render(); }
    if (k === 'Escape') { if (S.overlay === 'inbox') return dismissOverlay(); if (S.search) { S.search = null; return render(); } if (sc === 'organize') { S.marked = {}; return go('home'); } if (sc !== 'home') return go('home'); return close(); }
    if (k === 'u') { hubRun(HU.st, HU.rd, 'undo'); return; }
    if (k === ':') return palOpen('');
    if (k === '/') { if (sc === 'home') { S.search = ''; render(); var si = root.querySelector('.cm-sinput'); if (si) si.focus(); } return; }
    if (sc === 'home') {
      var r = rows();
      if (dn) S.cur = Math.min(r.length - 1, S.cur + 1); else if (up) S.cur = Math.max(0, S.cur - 1);
      else if (k === 'Enter' || k === 'c' || k === 'r') return openCur(k === 'c' ? 'canvas' : k === 'r' ? 'reader' : 'open');
      else if (k === 'l' || k === 'ArrowRight') return go('columns');
      else if (k === 's') { var sw = r[S.cur]; if (sw && sw.i >= 0) { toggleStar(sw.i); S.starPop = sw.i; } }
      else if (k === 'S') S.asc = !S.asc;
      else if (k === 'f') S.pop = { i: 0, c: S.filters[0] };
      else if (k === 'p') setPicks(!S.picks);
      else if (k === ' ') { var w = r[S.cur]; if (w) { S.marked = {}; S.marked[w.i] = true; S.ocur = w.i; S.mv = 0; return go('organize'); } }
      else return false;
    } else if (sc === 'columns') {
      var lens = [col0().length, 2, colRows().length], cc = ['c0', 'c1', 'c2'][S.col];
      if (dn) S[cc] = Math.min(lens[S.col] - 1, S[cc] + 1); else if (up) S[cc] = Math.max(0, S[cc] - 1);
      else if (k === 'h' || k === 'ArrowLeft') { if (S.col === 0) return go('home'); S.col--; }
      else if (k === 'l' || k === 'ArrowRight') { if (S.col === 1 && S.c1 === 1) return go('files'); if (S.col < 2) S.col++; }
      else if (k === 'Enter' && S.col === 1) { if (S.c1 === 1) return go('files'); S.col = 2; }
      else if (k === 'Enter' || k === 'c' || k === 'r') return openCur(k === 'c' ? 'canvas' : k === 'r' ? 'reader' : 'open');
      else return false;
    } else if (sc === 'files') {
      var cols = filesCols(), n2 = allCards().length;
      if (k === 'l' || k === 'ArrowRight') S.fcur = Math.min(n2 - 1, S.fcur + 1);
      else if (k === 'h' || k === 'ArrowLeft') {
        if (S.fcur % cols === 0) {   /* left edge: h goes back where Files was entered from */
          if (S.filesBack === 'columns') { go('columns'); S.col = 1; S.c1 = 1; return render(); }
          return go(S.filesBack || 'home');
        }
        S.fcur = S.fcur - 1;
      }
      else if (dn) S.fcur = Math.min(n2 - 1, S.fcur + cols); else if (up) S.fcur = Math.max(0, S.fcur - cols);
      else if (k === 'o') return go('columns');
      else if (k === 'Enter') return openCur();
      else return false;
    } else if (sc === 'organize') {
      if (dn) S.ocur = Math.min(12, S.ocur + 1); else if (up) S.ocur = Math.max(0, S.ocur - 1);
      else if (k === ' ') { if (S.ocur >= 0) { if (S.marked[S.ocur]) delete S.marked[S.ocur]; else S.marked[S.ocur] = true; } }
      else if (k === 'm') S.mv = (S.mv + 1) % MOVE_TO.length;
      else if (k === 'Enter') return moveHere();
      else return false;
    } else if (sc === 'inbox') {
      var l = pendingShown();
      if (dn) S.icur = Math.min(l.length - 1, S.icur + 1); else if (up) S.icur = Math.max(0, S.icur - 1);
      else if (k === 'y' || k === 'a' || k === 'n' || k === 'N') decide(k);
      else if (k === 'Enter') return openCur();
      else return false;
    }
    render();
  }
  /* Enter / Open / Canvas / Reader on a thread or workspace: tell the host, then close. */
  function openCur(mode) {
    var name = null;
    if (S.overlay === 'inbox') { var p0 = pendingShown()[S.icur]; if (p0) name = p0.path[1]; }
    else if (S.screen === 'home') { var r = rows(); if (r[S.cur]) name = r[S.cur].name; }
    else if (S.screen === 'columns') { var cr = colRows()[S.c2]; name = S.col === 2 ? (cr ? (cr.live ? cr.live.title : cr.label) : null) : col0()[S.c0]; }
    else if (S.screen === 'files') { var a = allCards()[S.fcur]; if (a) name = a.g.label; }
    else if (S.screen === 'inbox' || S.overlay === 'inbox') { var p = pendingShown()[S.icur]; if (p) name = p.path[1]; }
    if (name == null && blank()) return;
    if (typeof onOpenThread === 'function') onOpenThread(name, mode || 'open');
    close();
  }
  function filesCols() { var g = root.querySelector('.cm-cards'); if (!g) return 4; return getComputedStyle(g).gridTemplateColumns.split(' ').length; }
  function setKey(k) {
    var st = S.set;
    if (st.whenOpen) { if (k === 'Escape') st.whenOpen = false; return render(); }
    if (k === 'Escape') return dismissOverlay();
    else if (k === 'j' || k === 'ArrowDown') st.row = 1;
    else if (k === 'k' || k === 'ArrowUp') st.row = 0;
    else if ((k === 'h' || k === 'l' || k === 'ArrowLeft' || k === 'ArrowRight') && st.row === 0) st.timeout = Math.max(10, Math.min(120, st.timeout + (k === 'h' || k === 'ArrowLeft' ? -5 : 5)));
    else if (k === 'Enter' && st.row === 1) st.whenOpen = true;
    else return false;
    render();
  }
  function onKey(e) {
    if (!root || !root.parentNode) return;
    var k = e.key, t = e.target;
    if (e.isComposing) return;
    if (k === 'Enter' && t && t.classList && t.classList.contains('cm-pc')) { e.preventDefault(); e.stopImmediatePropagation(); t.click(); return; }
    if ((e.ctrlKey || e.metaKey) && k.toLowerCase() === 'k') { e.preventDefault(); e.stopImmediatePropagation(); if (S.pal && S.pal.open) { if (S.palOnly) close(); else { S.pal.open = false; render(); } } else palOpen(''); return; }
    if (e.ctrlKey && !e.metaKey && !e.altKey && k.toLowerCase() === 'r' && !(t && t.tagName === 'INPUT')) { e.preventDefault(); e.stopImmediatePropagation(); hubRun(HU.rd, HU.st, 'redo'); return; }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    e.stopImmediatePropagation();
    if (S.pal && S.pal.open) {
      var f = palFound(), handled = true;
      if (k === 'Escape') { if (S.palOnly) { S.palOnly = false; close(); } else { S.pal.open = false; render(); } }
      else if (k === 'ArrowDown') { S.pal.row = Math.min(f.length - 1, S.pal.row + 1); palRefresh(); var c = root.querySelector('.pr.cur'); if (c) c.scrollIntoView({ block: 'nearest' }); }
      else if (k === 'ArrowUp') { S.pal.row = Math.max(0, S.pal.row - 1); palRefresh(); var c2 = root.querySelector('.pr.cur'); if (c2) c2.scrollIntoView({ block: 'nearest' }); }
      else if (k === 'Enter') palRun();
      else handled = false;
      if (handled) { e.preventDefault(); e.stopPropagation(); }
      return;
    }
    if (t && t.classList && t.classList.contains('cm-cinput')) {
      if (k === 'Enter') addCollection(t.value); else if (k === 'Escape') { S.addColl = null; render(); }
      return;
    }
    if (t && t.tagName === 'INPUT') {
      if (k === 'Escape') { S.search = null; render(); e.stopPropagation(); } else if (k === 'Enter') { t.blur(); } else if (k === 'ArrowDown') { t.blur(); }
      return;
    }
    if (key(k) !== false) { e.preventDefault(); e.stopPropagation(); }
  }

  /* ---------- public api ---------- */
  var lastFocus = null;
  function open(screen, opts) {
    if (!(root && root.parentNode)) lastFocus = document.activeElement;
    if (!root) {
      root = document.createElement('div');
      root.addEventListener('click', onClick);
      root.addEventListener('mousedown', onDown);
      root.addEventListener('mouseover', onHover);
      root.addEventListener('mouseleave', extHide);
      root.addEventListener('focusin', function (e) { var n = e.target.closest && e.target.closest('.cm-sidebar.ic .cm-nav'); if (n) extShow(n); });
      root.addEventListener('focusout', extHide);
      root.addEventListener('input', onInput);
    }
    S.screen = { home: 'home', inbox: 'home', threads: 'columns', columns: 'columns', files: 'files', organize: 'organize', settings: 'home', palette: 'home' }[screen] || 'home';
    S.overlay = screen === 'settings' || screen === 'inbox' ? screen : null;
    S.only = screen === 'settings' || screen === 'inbox' ? screen : null;
    S.palOnly = screen === 'palette';
    root.dataset.enter = '1'; setTimeout(function () { if (root) delete root.dataset.enter; }, 450);
    S.pal = { text: screen === 'palette' && opts && opts.query ? String(opts.query) : '', row: 0, open: screen === 'palette' };
    S.cur = 0; S.col = 2; S.c0 = 0; S.c1 = 0; S.c2 = 0; S.fcur = 0; S.ftab = 0; S.icur = 0; S.ifilter = null; S.search = null; S.pop = null; S.list = 'home'; S.newMenu = false; S.addColl = null; S.decOpen = false; S.keys = false;
    if (screen === 'columns' || screen === 'threads') { var pk = opts && opts.pick ? String(opts.pick).toLowerCase() : '', rr = colRows(), pi = rr.map(function (r) { return (r.live ? r.live.title : r.label).toLowerCase(); }).indexOf(pk); if (pi >= 0) { S.col = 2; S.c2 = pi; } }
    if (screen === 'organize') { S.marked = { 5: true, 9: true, 11: true }; S.ocur = -1; S.mv = 0; }
    document.body.appendChild(root);
    if (!tickTimer) tickTimer = setInterval(tickPills, 1000);
    render();
    if (S.palOnly) { var inp = root.querySelector('.cm-pinput'); if (inp) { inp.focus(); inp.setSelectionRange(inp.value.length, inp.value.length); } }
  }
  var tickTimer = null;
  function close() {
    if (tickTimer) { clearInterval(tickTimer); tickTimer = null; }
    try { window.dispatchEvent(new Event('clersemenu:close')); } catch (e) {}
    S.palOnly = false; S.only = null; S.overlay = null;
    if (root && root.parentNode) root.parentNode.removeChild(root);
    if (lastFocus && lastFocus.focus && document.contains(lastFocus)) lastFocus.focus();
    lastFocus = null;
  }
  S.pending = PENDING.slice(); S.decided = DECIDED0.slice();
  var lastPending = PENDING.length;
  function pendingCount() { return blank() ? 0 : S.pending.length; }
  function emitPending() {
    var n = pendingCount();
    if (n === lastPending) return;
    lastPending = n;
    window.dispatchEvent(new CustomEvent('clersemenu:pending', { detail: n }));
  }
  window.addEventListener('resize', function () { if (root && root.parentNode) render(); });
  // window capture runs before any document capture listener, so the menu is modal for keys.
  window.addEventListener('keydown', onKey, true);
  window.ClerseMenu = { open: open, close: close,
    setData: function (d) { DATA = d === 'blank' ? 'blank' : 'filled'; S.cur = 0; S.icur = 0; S.fcur = 0; S.c2 = 0; emitPending(); if (root && root.parentNode) render(); },
    get pending() { return pendingCount(); },
    resetInbox: function () { S.pending = PENDING.slice(); S.decided = DECIDED0.slice(); S.icur = 0; emitPending(); if (root && root.parentNode) render(); },   /* the looks demos put the inbox back after deciding in it */
    get data() { return DATA; },
    get onNewChat() { return onNewChat; }, set onNewChat(f) { onNewChat = f; },
    get onNewWorkspace() { return onNewWorkspace; }, set onNewWorkspace(f) { onNewWorkspace = f; },
    get onLiveChats() { return onLiveChats; }, set onLiveChats(f) { onLiveChats = f; },
    get onOpenThread() { return onOpenThread; }, set onOpenThread(f) { onOpenThread = f; } };
})();
