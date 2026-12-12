"use strict";
const Badge = require(require("node:path").resolve(".github/components/quality/reporting/badges.cjs"));
const esc = value => String(value).replace(/[&<>"\x27]/g, c => "&#" + c.charCodeAt(0) + ";");
function centered(items) {
    return '<div align="center">\n  ' + items.join("\n  ") + '\n</div>';
}
function badge(theme,label,value,slot,icon,href) {
    const image = '<img alt="' + esc(label + ": " + value) + '" src="' +
        esc(Badge.url(theme,{label,value,slot,icon})) + '">';
    return href ? '<a href="' + esc(href) + '">' + image + '</a>' : image;
}
function table(head, rows) {
    return '<div align="center">\n<table align="center">\n<thead><tr>' +
        head.map(cell => "<th>" + esc(cell) + "</th>").join("") + '</tr></thead>\n<tbody>\n' +
        rows.map(row => "<tr>" + row.map(([alignment, html]) =>
            '<td align="' + alignment + '">' + html + "</td>").join("") + "</tr>").join("\n") +
        '\n</tbody>\n</table>\n</div>';
}
module.exports = {esc,centered,badge,table};
