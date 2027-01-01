// Word, Excel and OpenDocument files made up for the viewers' tests: only what
// a program that opens them needs to find.
import { packed } from "./shapes.mjs";

const HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
const TYPE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const rels = (list) => `${HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${list.map(([id, type, to, out]) => `<Relationship Id="${id}" Type="${TYPE}/${type}" Target="${to}"${out ? ' TargetMode="External"' : ""}/>`).join("")}</Relationships>`;
const types = (main, more) => `${HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="${main}" ContentType="application/vnd.openxmlformats-officedocument.${more}.main+xml"/></Types>`;

// `sheets`: [name, what is in <worksheet>, its rels, how it is hidden]; `styles` the inside of <styleSheet>, `texts` the shared ones
export function xlsxFiles({ sheets = [["Sheet1", "<sheetData/>"]], styles = "", texts = [], book = "", names = [], more = [] } = {}) {
  return [
    ["[Content_Types].xml", types("/xl/workbook.xml", "spreadsheetml.sheet")],
    ["_rels/.rels", rels([["r1", "officeDocument", "xl/workbook.xml"]])],
    ["xl/workbook.xml", `${HEAD}<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="${TYPE}">${book}<sheets>${sheets.map(([name, , , state], i) => `<sheet name="${name}" sheetId="${i + 1}" r:id="s${i}"${state ? ` state="${state}"` : ""}/>`).join("")}</sheets></workbook>`],
    ["xl/_rels/workbook.xml.rels", rels([...sheets.map((_, i) => [`s${i}`, "worksheet", `worksheets/sheet${i + 1}.xml`]), ["st", "styles", "styles.xml"], ["sh", "sharedStrings", "sharedStrings.xml"], ...names])],
    ["xl/styles.xml", `${HEAD}<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">${styles}</styleSheet>`],
    ["xl/sharedStrings.xml", `${HEAD}<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">${texts.map((t) => (t.startsWith("<") ? `<si>${t}</si>` : `<si><t>${t}</t></si>`)).join("")}</sst>`],
    ...sheets.flatMap(([, inside, own], i) => [[`xl/worksheets/sheet${i + 1}.xml`, `${HEAD}<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="${TYPE}">${inside}</worksheet>`], ...(own ? [[`xl/worksheets/_rels/sheet${i + 1}.xml.rels`, rels(own)]] : [])]),
    ...more,
  ];
}
export const xlsx = (of) => packed(xlsxFiles(of));
const column = (c) => { let s = ""; for (let n = c + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; };
// rows of cells: a number, a text, or [value, style]
export const rows = (all, from = 0) => all.map((r, i) => `<row r="${from + i + 1}">${r.map((v, c) => { const [w, s] = [v].flat(), at = `r="${column(c)}${from + i + 1}"${s ? ` s="${s}"` : ""}`; return w === null || w === undefined ? (s ? `<c ${at}/>` : "") : typeof w === "number" ? `<c ${at}><v>${w}</v></c>` : `<c ${at} t="inlineStr"><is><t>${w}</t></is></c>`; }).join("")}</row>`).join("");

// styles: 1 dollars, 2 a day, 3 percent, 4 bold on blue, 5 wrapped, 6 in the middle with a line round it
export const LOOKS = `<numFmts count="1"><numFmt numFmtId="170" formatCode="&quot;$&quot;#,##0.00;[Red]\\(&quot;$&quot;#,##0.00\\)"/></numFmts>
<fonts count="2"><font><sz val="11"/></font><font><b/><sz val="11"/><color rgb="FFFFFFFF"/></font></fonts>
<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF1D4470"/></patternFill></fill></fills>
<borders count="2"><border/><border><left style="medium"/><right style="medium"/><top style="medium"/><bottom style="medium"/></border></borders>
<cellXfs count="7"><xf numFmtId="0"/><xf numFmtId="170"/><xf numFmtId="15"/><xf numFmtId="10"/><xf numFmtId="0" fontId="1" fillId="2"/><xf numFmtId="0"><alignment wrapText="1"/></xf><xf numFmtId="0" borderId="1"><alignment horizontal="center" vertical="center"/></xf></cellXfs>`;
// a sheet's notes: [cell, words], as Excel writes them
export const noteFile = (all) => `${HEAD}<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>Ann</author></authors><commentList>${all.map(([at, words]) => `<comment ref="${at}" authorId="0"><text><r><rPr><b/></rPr><t>Ann:</t></r><r><t xml:space="preserve">\n${words}</t></r></text></comment>`).join("")}</commentList></comments>`;
// a budget as one keeps it: heads that stand still, dollars, days, percent; a second sheet with cells made one, a third hidden
const ITEMS = [["Rent", 1250, 0.42], ["Food", 480.5, 0.16], ["Travel", -120.25, 0.04], ["Savings", 1100, 0.38]];
// `only`: filtered by an item; `tabs`: its sheets as they are to be, each by its name and which of these it is, or none
// a chart's file, of what is inside its plot area; and where it lies
export const chartFile = (plot, { title = "", legend = "r", more = "" } = {}) => `${HEAD}<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart>${title && `<c:title><c:tx><c:rich><a:p><a:r><a:t>${title}</a:t></a:r></a:p></c:rich></c:tx></c:title>`}<c:autoTitleDeleted val="${title ? 0 : 1}"/><c:plotArea>${plot}</c:plotArea>${legend && `<c:legend><c:legendPos val="${legend}"/></c:legend>`}${more}</c:chart></c:chartSpace>`;
export const series = (i, name, vals, { cats = "", last = [], more = "" } = {}) => `<c:ser><c:idx val="${i}"/><c:order val="${i}"/><c:tx><c:strRef><c:f>${name}</c:f></c:strRef></c:tx>${more}${cats && `<c:cat><c:strRef><c:f>${cats}</c:f></c:strRef></c:cat>`}<c:val><c:numRef><c:f>${vals}</c:f><c:numCache><c:ptCount val="${last.length}"/>${last.map((v, k) => `<c:pt idx="${k}"><c:v>${v}</c:v></c:pt>`).join("")}</c:numCache></c:numRef></c:val></c:ser>`;
export const AXES = '<c:catAx><c:axId val="1"/><c:axPos val="b"/></c:catAx><c:valAx><c:axId val="2"/><c:axPos val="l"/><c:majorGridlines/></c:valAx>', ON = '<c:axId val="1"/><c:axId val="2"/>';
// a sheet's drawing of charts, each [from, to] as [column, row]; its files in the package, as the `more` of xlsx
export const drawing = (n, all) => [
  [`xl/drawings/drawing${n}.xml`, `${HEAD}<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="${TYPE}">${all.map(([[c, r], [c2, r2]], i) => `<xdr:twoCellAnchor><xdr:from><xdr:col>${c}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>${r}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>${c2}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>${r2}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="${i + 2}" name="Chart ${i + 1}"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="c${i}"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>`).join("")}</xdr:wsDr>`],
  [`xl/drawings/_rels/drawing${n}.xml.rels`, rels(all.map((_, i) => [`c${i}`, "chart", `../charts/chart${n}${i}.xml`]))],
  ...all.map(([, , file], i) => [`xl/charts/chart${n}${i}.xml`, file]),
];
const drawnAs = (title, lines) => chartFile(`${lines ? '<c:lineChart><c:grouping val="standard"/>' : '<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>'}${series(0, "Budget!$C$1", "Budget!$C$2:$C$5", { cats: "Budget!$A$2:$A$5", last: [1250, 480.5, -120.25, 1100] })}${ON}</c:${lines ? "line" : "bar"}Chart>${AXES}`, { title, legend: "" });
// `notes`: [cell, words] on the first sheet; `chart`: with one beside its cells, of its first four rows; `title`, `lines`: above it, and in place of columns
export const budget = ({ rent = 1250, many = 60, only = "", tabs = null, chart = false, frozen = [1, 1], merged = "", title = "Where it goes", lines = false, notes = [] } = {}) => xlsx({ styles: LOOKS, texts: ["never shown"], sheets: ((all) => tabs?.map(([name, i]) => (i === undefined ? [name, "<sheetData/>"] : [name, ...all[i].slice(1)])) ?? all)([
  ["Budget", `<sheetViews><sheetView workbookViewId="0">${frozen ? `<pane xSplit="${frozen[1]}" ySplit="${frozen[0]}" topLeftCell="B2" state="frozen"/>` : ""}</sheetView></sheetViews><cols><col min="1" max="1" width="18" customWidth="1"/><col min="2" max="4" width="13" customWidth="1"/><col min="6" max="6" width="4" customWidth="1"/></cols><sheetData>${rows([["Item", "Day", "Amount", "Share", "Note"].map((t) => [t, 4]), ...Array.from({ length: many }, (_, i) => { const [n, a, s] = ITEMS[i % 4]; return [n, [46023 + i * 7, 2], [n === "Rent" ? rent : a, 1], [s, 3], i % 5 ? null : "A note that runs over the cells after it", null, i ? null : 123456789]; })]).replace(/<row r="(\d+)"/g, (row, r) => (only && r > 1 && ITEMS[(r - 2) % 4][0] !== only ? `${row} hidden="1"` : row))}</sheetData>${only && `<autoFilter ref="A1:E${many + 1}"><filterColumn colId="0"><filters><filter val="${only}"/></filters></filterColumn></autoFilter>`}${merged && `<mergeCells><mergeCell ref="${merged}"/></mergeCells>`}${chart ? '<drawing r:id="d2"/>' : ""}`, chart || notes.length ? [...(chart ? [["d2", "drawing", "../drawings/drawing2.xml"]] : []), ...(notes.length ? [["n1", "comments", "../comments1.xml"]] : [])] : null],
  ["Merged", `<sheetData>${rows([["Where it goes"], [null, ["Tall and wide", 6]], ["=1+1"]])}<row r="9"><c r="A9" t="e"><v>#DIV/0!</v></c><c r="B9" t="b"><v>1</v></c></row></sheetData><mergeCells><mergeCell ref="B2:D6"/></mergeCells><hyperlinks><hyperlink ref="A1" r:id="h1"/><hyperlink ref="A3" r:id="h2"/></hyperlinks><drawing r:id="d1"/>`, [["h1", "hyperlink", "https://example.org/budget", true], ["h2", "hyperlink", "javascript:window.ran=1", true], ["d1", "drawing", "../drawings/drawing1.xml"]]],
  ["Secret", `<sheetData>${rows([["hidden words"]])}</sheetData>`, null, "hidden"]]), more: [["xl/drawings/drawing1.xml", `${HEAD}<wsDr><graphicFrame><chart/></graphicFrame></wsDr>`], ...(chart ? drawing(2, [[...(chart === true ? [[8, 2], [14, 16]] : chart), drawnAs(title, lines)]]) : []), ...(notes.length ? [["xl/comments1.xml", noteFile(notes)]] : [])] });

// `body` the inside of <w:body>; `names`: [id, type, to, outside]; `parts`: more files
export function docxFiles({ body = "", styles = "", lists = "", names = [], parts = [], notes = "" } = {}) {
  const W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"';
  return [
    ["[Content_Types].xml", types("/word/document.xml", "wordprocessingml.document")],
    ["_rels/.rels", rels([["r1", "officeDocument", "word/document.xml"]])],
    ["word/document.xml", `${HEAD}<w:document ${W}><w:body>${body}</w:body></w:document>`],
    ["word/_rels/document.xml.rels", rels([["st", "styles", "styles.xml"], ["nu", "numbering", "numbering.xml"], ["fn", "footnotes", "footnotes.xml"], ...names])],
    ["word/styles.xml", `${HEAD}<w:styles ${W}>${styles}</w:styles>`],
    ["word/numbering.xml", `${HEAD}<w:numbering ${W}>${lists}</w:numbering>`],
    ["word/footnotes.xml", `${HEAD}<w:footnotes ${W}>${notes}</w:footnotes>`],
    ...parts.map(([n, t]) => [n, typeof t === "string" ? t.replace("W!", W) : t]),
  ];
}
export const docx = (of) => packed(docxFiles(of));
export const run = (text, how = "") => `<w:r>${how && `<w:rPr>${how}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
export const para = (inside, how = "") => `<w:p>${how && `<w:pPr>${how}</w:pPr>`}${inside.startsWith("<") || !inside ? inside : run(inside)}</w:p>`;
export const cell = (inside, how = "") => `<w:tc>${how && `<w:tcPr>${how}</w:tcPr>`}${inside.startsWith("<") ? inside : para(inside)}</w:tc>`;
export const table = (all) => `<w:tbl><w:tblPr><w:tblBorders>${["top", "left", "bottom", "right", "insideH", "insideV"].map((k) => `<w:${k} w:val="single" w:sz="8" w:color="444444"/>`).join("")}</w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>${all.map((r) => `<w:tr>${r.join("")}</w:tr>`).join("")}</w:tbl>`;
export const drawn = (id, w, h, alt = "") => `<w:r><w:drawing><wp:inline><wp:extent cx="${w * 9525}" cy="${h * 9525}"/><wp:docPr id="1" name="p" descr="${alt}"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="${id}"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>`;
export const STYLES = `<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:rPr><w:b/><w:color w:val="2E74B5"/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="H2"><w:name w:val="heading 2"/><w:basedOn w:val="H1"/><w:rPr><w:sz w:val="26"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="List"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:contextualSpacing/></w:pPr></w:style>`;
export const LISTS = `<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1.%2)"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="2"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="\uf0b7"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr><w:rPr><w:rFonts w:ascii="Symbol"/></w:rPr></w:lvl></w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="2"/></w:num><w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>`;
export const item = (text, list, level = 0) => para(text, `<w:pStyle w:val="List"/><w:numPr><w:ilvl w:val="${level}"/><w:numId w:val="${list}"/></w:numPr>`);
// a report of three pages: headings, lists, a table, a picture, links, a note, a head and a foot with the page's number
export const report = ({ picture, title = "Annual report" }) => docx({ styles: STYLES, lists: LISTS,
  names: [["pi", "image", "media/one.png"], ["li", "hyperlink", "https://example.org/a?b=1&amp;c=2", true], ["ba", "hyperlink", "javascript:window.ran=1", true], ["he", "header", "header1.xml"], ["fo", "footer", "footer1.xml"]],
  notes: `<w:footnote w:id="2">${para("What the note says")}</w:footnote>`,
  parts: [["word/media/one.png", picture], ["word/header1.xml", `${HEAD}<w:hdr W!>${para("Commonty")}</w:hdr>`], ["word/footer1.xml", `${HEAD}<w:ftr W!>${para('<w:r><w:t xml:space="preserve">Page </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>9</w:t></w:r></w:fldSimple>')}</w:ftr>`]],
  body: [para(title, '<w:pStyle w:val="H1"/>'), para(`${run("Plain, ")}${run("bold", "<w:b/>")}${run(", ")}${run("italic", "<w:i/>")}${run(" and ")}${run("marked", '<w:highlight w:val="yellow"/>')}<w:r><w:footnoteReference w:id="2"/></w:r>${run(". ")}<w:hyperlink r:id="li">${run("A link")}</w:hyperlink>${run(" ")}<w:hyperlink r:id="ba">${run("no link")}</w:hyperlink>${run(" ")}<w:hyperlink w:anchor="end">${run("To the end")}</w:hyperlink>`),
    item("First", 1), item("Second", 1), item("Inside", 1, 1), item("Third", 1), item("A point", 2),
    para(`<w:r><w:br w:type="page"/></w:r>`), para("Figures", '<w:pStyle w:val="H2"/>'),
    table([[cell("Item"), cell("Amount", '<w:gridSpan w:val="2"/>')], [cell("Rent", '<w:vMerge w:val="restart"/>'), cell("1,250"), cell("a")], [cell("", "<w:vMerge/>").replace(para(""), "<w:p/>"), cell("480"), cell("b")]]),
    para(drawn("pi", 240, 120, "A blue block")),
    `<w:p><w:r><w:lastRenderedPageBreak/></w:r><w:bookmarkStart w:id="0" w:name="end"/>${run("The end.")}<w:del>${run("gone")}</w:del></w:p>`,
    '<w:sectPr><w:headerReference w:type="default" r:id="he"/><w:footerReference w:type="default" r:id="fo"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>'].join("") });

// OpenDocument: `kind` is text or spreadsheet, `inside` what stands in it
const NS = ["office", "style", "text", "table", "draw", "config", "number"].map((n) => `xmlns:${n}="urn:oasis:names:tc:opendocument:xmlns:${n}:1.0"`).join(" ") + ' xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"';
export const odfFiles = (kind, inside, { styles = "", settings = "", locked = false, more = [] } = {}) => [
  ["mimetype", `application/vnd.oasis.opendocument.${kind}`],
  ["META-INF/manifest.xml", `${HEAD}<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="content.xml">${locked ? "<manifest:encryption-data/>" : ""}</manifest:file-entry></manifest:manifest>`],
  ["content.xml", `${HEAD}<office:document-content ${NS}><office:automatic-styles>${styles}</office:automatic-styles><office:body><office:${kind}>${inside}</office:${kind}></office:body></office:document-content>`],
  ...(settings ? [["settings.xml", `${HEAD}<office:document-settings ${NS}><office:settings>${settings}</office:settings></office:document-settings>`]] : []), ...more];
export const odf = (...of) => packed(odfFiles(...of));
export const letter = (picture) => odf("text", `<text:h text:outline-level="1">A letter</text:h><text:p text:style-name="B">Bold<text:s text:c="2"/>and <text:span text:style-name="I">italic</text:span><text:line-break/>next <text:a xlink:href="https://example.org/">a link</text:a></text:p>
<text:list text:style-name="L"><text:list-item><text:p>One</text:p></text:list-item><text:list-item><text:p>Two</text:p><text:list><text:list-item><text:p>In it</text:p></text:list-item></text:list></text:list-item></text:list>
<table:table><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>Wide</text:p></table:table-cell><table:covered-table-cell/></table:table-row><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row></table:table>
<text:p text:style-name="N">On the next page <draw:frame svg:width="2in" svg:height="1in"><draw:image xlink:href="Pictures/one.png"/></draw:frame></text:p>`, { styles: '<style:style style:name="B" style:family="paragraph"><style:text-properties fo:font-weight="bold"/></style:style><style:style style:name="I" style:family="text"><style:text-properties fo:font-style="italic"/></style:style><style:style style:name="N" style:family="paragraph"><style:paragraph-properties fo:break-before="page"/></style:style><text:list-style style:name="L"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/><text:list-level-style-bullet text:level="2" text:bullet-char="•"/></text:list-style>', more: picture ? [["Pictures/one.png", picture]] : [] });
export const accounts = () => odf("spreadsheet", `<table:table table:name="Accounts"><table:table-column table:style-name="C"/><table:table-column table:number-columns-repeated="3"/>
<table:table-row><table:table-cell table:number-columns-spanned="2" office:value-type="string"><text:p>Year <text:a xlink:href="https://example.org/">2026</text:a></text:p></table:table-cell><table:covered-table-cell/></table:table-row>
<table:table-row table:number-rows-repeated="3"><table:table-cell office:value-type="currency" office:value="12.5"><text:p>12,50 €</text:p></table:table-cell><table:table-cell table:style-name="Y" office:value-type="percentage" office:value="0.5"><text:p>50%</text:p></table:table-cell></table:table-row>
<table:table-row table:number-rows-repeated="1048572"><table:table-cell table:number-columns-repeated="16384"/></table:table-row></table:table><table:table table:name="More"><table:table-row><table:table-cell office:value-type="string"><text:p>second</text:p></table:table-cell></table:table-row></table:table>`, { styles: '<style:style style:name="C" style:family="table-column"><style:table-column-properties style:column-width="2in"/></style:style><style:style style:name="Y" style:family="table-cell"><style:table-cell-properties fo:background-color="#ffff00"/></style:style>' });
