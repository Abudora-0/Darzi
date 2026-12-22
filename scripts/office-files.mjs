// The smallest Office files that Word, Excel and PowerPoint open without a repair prompt.
import { crc32 } from "node:zlib";

const A = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const P = "http://schemas.openxmlformats.org/presentationml/2006/main";
const S = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const TYPES = "application/vnd.openxmlformats-officedocument";

const rels = (list) =>
  `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${list
    .map(([type, target], i) => `<Relationship Id="rId${i + 1}" Type="${R}/${type}" Target="${target}"/>`)
    .join("")}</Relationships>`;

/** A zip with stored entries, which is all an Office file needs. */
function zip(files) {
  const parts = [];
  const directory = [];
  let offset = 0;
  for (const [name, text] of Object.entries(files)) {
    const path = Buffer.from(name);
    const data = Buffer.from(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?>${text}`);
    const common = Buffer.alloc(26);
    common.writeUInt16LE(20, 0);
    common.writeUInt16LE(0x5c21, 8);
    common.writeUInt32LE(crc32(data), 10);
    common.writeUInt32LE(data.length, 14);
    common.writeUInt32LE(data.length, 18);
    common.writeUInt16LE(path.length, 22);
    parts.push(Buffer.from("PK\x03\x04"), common, path, data);
    const tail = Buffer.alloc(14);
    tail.writeUInt32LE(offset, 10);
    directory.push(Buffer.from("PK\x01\x02\x14\x00"), common, tail, path);
    offset += 30 + path.length + data.length;
  }
  const count = Object.keys(files).length;
  const index = Buffer.concat(directory);
  const end = Buffer.alloc(22);
  end.write("PK\x05\x06");
  end.writeUInt16LE(count, 8);
  end.writeUInt16LE(count, 10);
  end.writeUInt32LE(index.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...parts, index, end]);
}

function office(main, types, files) {
  const overrides = Object.entries(types).map(([part, type]) => `<Override PartName="/${part}" ContentType="${TYPES}.${type}+xml"/>`);
  return zip({
    "[Content_Types].xml": `<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>${overrides.join("")}</Types>`,
    "_rels/.rels": rels([["officeDocument", main]]),
    ...files,
  });
}

const paragraph = (text) => `<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`;
export const docx = () =>
  office("word/document.xml", { "word/document.xml": "wordprocessingml.document.main" }, {
    "word/document.xml": `<w:document xmlns:w="${W}"><w:body>${paragraph("First page")}<w:p><w:r><w:br w:type="page"/></w:r></w:p>${paragraph("دوسرا صفحہ")}</w:body></w:document>`,
  });

const cell = (value) => (typeof value === "number" ? `<c><v>${value}</v></c>` : `<c t="inlineStr"><is><t>${value}</t></is></c>`);
export const xlsx = () =>
  office("xl/workbook.xml", { "xl/workbook.xml": "spreadsheetml.sheet.main", "xl/worksheets/sheet1.xml": "spreadsheetml.worksheet" }, {
    "xl/workbook.xml": `<workbook xmlns="${S}" xmlns:r="${R}"><sheets><sheet name="Cloth" sheetId="1" r:id="rId1"/></sheets></workbook>`,
    "xl/_rels/workbook.xml.rels": rels([["worksheet", "worksheets/sheet1.xml"]]),
    "xl/worksheets/sheet1.xml": `<worksheet xmlns="${S}"><sheetData>${[["Item", "Meters"], ["Cotton", 12], ["Silk", 7]].map((row) => `<row>${row.map(cell).join("")}</row>`).join("")}</sheetData></worksheet>`,
  });

const tree = (inner = "") => `<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>${inner}</p:spTree></p:cSld>`;
const slide = (text) =>
  `<p:sld xmlns:a="${A}" xmlns:r="${R}" xmlns:p="${P}">${tree(
    `<p:sp><p:nvSpPr><p:cNvPr id="2" name="Text"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="900000" y="900000"/><a:ext cx="6000000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US" sz="3200"/><a:t>${text}</a:t></a:r></a:p></p:txBody></p:sp>`,
  )}</p:sld>`;
const colors = Object.entries({ dk1: "17142E", lt1: "FFFFFF", dk2: "17142E", lt2: "E4E4EF", accent1: "3730EB", accent2: "D2F04A", accent3: "A5A1F2", accent4: "56536E", accent5: "C9C8DB", accent6: "D3D2E3", hlink: "3730EB", folHlink: "56536E" })
  .map(([name, hex]) => `<a:${name}><a:srgbClr val="${hex}"/></a:${name}>`)
  .join("");
const fill = `<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>`;
const font = (name) => `<a:${name}><a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface=""/></a:${name}>`;
const theme = `<a:theme xmlns:a="${A}" name="Plain"><a:themeElements><a:clrScheme name="Plain">${colors}</a:clrScheme><a:fontScheme name="Plain">${font("majorFont")}${font("minorFont")}</a:fontScheme><a:fmtScheme name="Plain"><a:fillStyleLst>${fill.repeat(3)}</a:fillStyleLst><a:lnStyleLst>${`<a:ln w="9525">${fill}</a:ln>`.repeat(3)}</a:lnStyleLst><a:effectStyleLst>${"<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3)}</a:effectStyleLst><a:bgFillStyleLst>${fill.repeat(3)}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>`;
const map = `<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>`;
export const pptx = () =>
  office(
    "ppt/presentation.xml",
    {
      "ppt/presentation.xml": "presentationml.presentation.main",
      "ppt/slideMasters/slideMaster1.xml": "presentationml.slideMaster",
      "ppt/slideLayouts/slideLayout1.xml": "presentationml.slideLayout",
      "ppt/slides/slide1.xml": "presentationml.slide",
      "ppt/slides/slide2.xml": "presentationml.slide",
      "ppt/theme/theme1.xml": "theme",
    },
    {
      "ppt/presentation.xml": `<p:presentation xmlns:a="${A}" xmlns:r="${R}" xmlns:p="${P}"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId3"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>`,
      "ppt/_rels/presentation.xml.rels": rels([["slideMaster", "slideMasters/slideMaster1.xml"], ["slide", "slides/slide1.xml"], ["slide", "slides/slide2.xml"], ["theme", "theme/theme1.xml"]]),
      "ppt/slideMasters/slideMaster1.xml": `<p:sldMaster xmlns:a="${A}" xmlns:r="${R}" xmlns:p="${P}">${tree()}${map}<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>`,
      "ppt/slideMasters/_rels/slideMaster1.xml.rels": rels([["slideLayout", "../slideLayouts/slideLayout1.xml"], ["theme", "../theme/theme1.xml"]]),
      "ppt/slideLayouts/slideLayout1.xml": `<p:sldLayout xmlns:a="${A}" xmlns:r="${R}" xmlns:p="${P}" type="blank">${tree()}</p:sldLayout>`,
      "ppt/slideLayouts/_rels/slideLayout1.xml.rels": rels([["slideMaster", "../slideMasters/slideMaster1.xml"]]),
      "ppt/slides/slide1.xml": slide("First slide"),
      "ppt/slides/slide2.xml": slide("Second slide"),
      "ppt/slides/_rels/slide1.xml.rels": rels([["slideLayout", "../slideLayouts/slideLayout1.xml"]]),
      "ppt/slides/_rels/slide2.xml.rels": rels([["slideLayout", "../slideLayouts/slideLayout1.xml"]]),
      "ppt/theme/theme1.xml": theme,
    },
  );
