//! Built-in OOXML style definitions (`word/styles.xml`) and list numbering
//! definitions (`word/numbering.xml`) tailored for clean bilingual CJK + Latin
//! academic/translation DOCX deliverables.

/// Returns `word/styles.xml` tuned for clean academic typography:
/// - Latin serif: Times New Roman
/// - East Asian (CJK): SimSun for body, SimHei for headings
/// - Adapts font scale, spacing, and indentation cleanly for 1-column vs 2-column papers.
pub fn styles_xml(two_column: bool) -> String {
    let (body_sz, body_line, body_after) = if two_column {
        ("19", "240", "60")
    } else {
        ("21", "276", "120")
    };
    let (title_sz, author_sz) = if two_column {
        ("30", "20")
    } else {
        ("34", "22")
    };
    let (h1_sz, h2_sz, h3_sz) = if two_column {
        ("22", "20", "19")
    } else {
        ("28", "24", "22")
    };
    let (abs_ind_l, abs_ind_r, abs_sz) = if two_column {
        ("0", "0", "18")
    } else {
        ("480", "480", "20")
    };
    let (cap_sz, bib_sz, bib_ind) = if two_column {
        ("17", "17", "320")
    } else {
        ("19", "19", "420")
    };
    let (tbl_pad_v, tbl_pad_h) = if two_column {
        ("36", "44")
    } else {
        ("60", "100")
    };

    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
          xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <w:docDefaults>
    <w:rPrDefault>
      <w:rPr>
        <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimSun" w:cs="Times New Roman"/>
        <w:sz w:val="{body_sz}"/>
        <w:szCs w:val="{body_sz}"/>
        <w:lang w:val="en-US" w:eastAsia="zh-CN" w:bidi="ar-SA"/>
      </w:rPr>
    </w:rPrDefault>
    <w:pPrDefault>
      <w:pPr>
        <w:jc w:val="both"/>
        <w:spacing w:after="{body_after}" w:line="{body_line}" w:lineRule="auto"/>
      </w:pPr>
    </w:pPrDefault>
  </w:docDefaults>

  <w:style w:type="paragraph" w:default="1" w:styleId="Normal">
    <w:name w:val="Normal"/>
    <w:qFormat/>
  </w:style>

  <w:style w:type="paragraph" w:styleId="Title">
    <w:name w:val="Title"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:jc w:val="center"/>
      <w:spacing w:before="60" w:after="100" w:line="260" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimHei"/>
      <w:b/>
      <w:sz w:val="{title_sz}"/>
      <w:szCs w:val="{title_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="Author">
    <w:name w:val="Author"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:pPr>
      <w:jc w:val="center"/>
      <w:spacing w:before="20" w:after="120" w:line="240" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:sz w:val="{author_sz}"/>
      <w:szCs w:val="{author_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="AbstractTitle">
    <w:name w:val="Abstract Title"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="AbstractBody"/>
    <w:pPr>
      <w:jc w:val="center"/>
      <w:spacing w:before="100" w:after="40"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimHei"/>
      <w:b/>
      <w:sz w:val="{h2_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="AbstractBody">
    <w:name w:val="Abstract"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:jc w:val="both"/>
      <w:ind w:left="{abs_ind_l}" w:right="{abs_ind_r}"/>
      <w:spacing w:after="100" w:line="235" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:sz w:val="{abs_sz}"/>
      <w:szCs w:val="{abs_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="Heading1">
    <w:name w:val="heading 1"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:jc w:val="left"/>
      <w:keepNext/>
      <w:keepLines/>
      <w:spacing w:before="180" w:after="60"/>
      <w:outlineLvl w:val="0"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimHei"/>
      <w:b/>
      <w:sz w:val="{h1_sz}"/>
      <w:szCs w:val="{h1_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="Heading2">
    <w:name w:val="heading 2"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:jc w:val="left"/>
      <w:keepNext/>
      <w:keepLines/>
      <w:spacing w:before="140" w:after="50"/>
      <w:outlineLvl w:val="1"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimHei"/>
      <w:b/>
      <w:sz w:val="{h2_sz}"/>
      <w:szCs w:val="{h2_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="Heading3">
    <w:name w:val="heading 3"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:jc w:val="left"/>
      <w:keepNext/>
      <w:keepLines/>
      <w:spacing w:before="120" w:after="40"/>
      <w:outlineLvl w:val="2"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimHei"/>
      <w:b/>
      <w:sz w:val="{h3_sz}"/>
      <w:szCs w:val="{h3_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="Heading4">
    <w:name w:val="heading 4"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:jc w:val="left"/>
      <w:keepNext/>
      <w:spacing w:before="100" w:after="40"/>
      <w:outlineLvl w:val="3"/>
    </w:pPr>
    <w:rPr>
      <w:b/>
      <w:i/>
      <w:sz w:val="{h3_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="Caption">
    <w:name w:val="caption"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:keepLines/>
      <w:jc w:val="both"/>
      <w:spacing w:before="40" w:after="100" w:line="220" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:sz w:val="{cap_sz}"/>
      <w:szCs w:val="{cap_sz}"/>
      <w:color w:val="222222"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="Quote">
    <w:name w:val="Quote"/>
    <w:basedOn w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:ind w:left="420" w:right="280"/>
      <w:pBdr>
        <w:left w:val="single" w:sz="12" w:space="8" w:color="CCCCCC"/>
      </w:pBdr>
      <w:spacing w:before="80" w:after="80"/>
    </w:pPr>
    <w:rPr>
      <w:i/>
      <w:color w:val="444444"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="CodeBlock">
    <w:name w:val="Code Block"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:jc w:val="left"/>
      <w:shd w:val="clear" w:color="auto" w:fill="F5F5F5"/>
      <w:ind w:left="160" w:right="160"/>
      <w:spacing w:before="40" w:after="40" w:line="220" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:eastAsia="SimSun" w:cs="Consolas"/>
      <w:sz w:val="16"/>
      <w:szCs w:val="16"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="BibliographyItem">
    <w:name w:val="Bibliography Item"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:jc w:val="both"/>
      <w:ind w:left="{bib_ind}" w:hanging="{bib_ind}"/>
      <w:spacing w:after="45" w:line="225" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:sz w:val="{bib_sz}"/>
      <w:szCs w:val="{bib_sz}"/>
    </w:rPr>
  </w:style>

  <w:style w:type="paragraph" w:styleId="FootnoteText">
    <w:name w:val="footnote text"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:spacing w:after="30" w:line="220" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:sz w:val="16"/>
      <w:szCs w:val="16"/>
    </w:rPr>
  </w:style>

  <w:style w:type="character" w:styleId="FootnoteReference">
    <w:name w:val="footnote reference"/>
    <w:rPr>
      <w:vertAlign w:val="superscript"/>
    </w:rPr>
  </w:style>

  <w:style w:type="character" w:styleId="Hyperlink">
    <w:name w:val="Hyperlink"/>
    <w:rPr>
      <w:color w:val="0563C1"/>
      <w:u w:val="single"/>
    </w:rPr>
  </w:style>

  <w:style w:type="table" w:styleId="AcademicTable">
    <w:name w:val="Academic Table"/>
    <w:tblPr>
      <w:tblCellMar>
        <w:top w:w="{tbl_pad_v}" w:type="dxa"/>
        <w:left w:w="{tbl_pad_h}" w:type="dxa"/>
        <w:bottom w:w="{tbl_pad_v}" w:type="dxa"/>
        <w:right w:w="{tbl_pad_h}" w:type="dxa"/>
      </w:tblCellMar>
    </w:tblPr>
  </w:style>
</w:styles>
"#
    )
}

/// Returns `word/numbering.xml` defining:
/// - `numId="1"`: bullet list (unordered, 4 levels)
/// - `numId="2"..`: distinct ordered lists (`decimal`/`lowerLetter`/`lowerRoman`/`upperLetter`),
///   each with explicit `startOverride=1` so every LaTeX `\begin{enumerate}` restarts cleanly at `1.`.
pub fn numbering_xml(ordered_list_count: u32) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:abstractNum w:abstractNumId="0">
    <w:multiLevelType w:val="hybridMultilevel"/>
    <w:lvl w:ilvl="0">
      <w:start w:val="1"/>
      <w:numFmt w:val="bullet"/>
      <w:lvlText w:val="•"/>
      <w:lvlJc w:val="left"/>
      <w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>
    </w:lvl>
    <w:lvl w:ilvl="1">
      <w:start w:val="1"/>
      <w:numFmt w:val="bullet"/>
      <w:lvlText w:val="◦"/>
      <w:lvlJc w:val="left"/>
      <w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr>
    </w:lvl>
    <w:lvl w:ilvl="2">
      <w:start w:val="1"/>
      <w:numFmt w:val="bullet"/>
      <w:lvlText w:val="▪"/>
      <w:lvlJc w:val="left"/>
      <w:pPr><w:ind w:left="2160" w:hanging="360"/></w:pPr>
    </w:lvl>
    <w:lvl w:ilvl="3">
      <w:start w:val="1"/>
      <w:numFmt w:val="bullet"/>
      <w:lvlText w:val="•"/>
      <w:lvlJc w:val="left"/>
      <w:pPr><w:ind w:left="2880" w:hanging="360"/></w:pPr>
    </w:lvl>
  </w:abstractNum>

  <w:abstractNum w:abstractNumId="1">
    <w:multiLevelType w:val="hybridMultilevel"/>
    <w:lvl w:ilvl="0">
      <w:start w:val="1"/>
      <w:numFmt w:val="decimal"/>
      <w:lvlText w:val="%1."/>
      <w:lvlJc w:val="left"/>
      <w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>
    </w:lvl>
    <w:lvl w:ilvl="1">
      <w:start w:val="1"/>
      <w:numFmt w:val="lowerLetter"/>
      <w:lvlText w:val="(%2)"/>
      <w:lvlJc w:val="left"/>
      <w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr>
    </w:lvl>
    <w:lvl w:ilvl="2">
      <w:start w:val="1"/>
      <w:numFmt w:val="lowerRoman"/>
      <w:lvlText w:val="%3."/>
      <w:lvlJc w:val="left"/>
      <w:pPr><w:ind w:left="2160" w:hanging="360"/></w:pPr>
    </w:lvl>
    <w:lvl w:ilvl="3">
      <w:start w:val="1"/>
      <w:numFmt w:val="upperLetter"/>
      <w:lvlText w:val="%4."/>
      <w:lvlJc w:val="left"/>
      <w:pPr><w:ind w:left="2880" w:hanging="360"/></w:pPr>
    </w:lvl>
  </w:abstractNum>

  <w:num w:numId="1">
    <w:abstractNumId w:val="0"/>
  </w:num>"#,
    );
    let count = ordered_list_count.max(1);
    for idx in 0..count {
        let num_id = 2 + idx;
        out.push_str(&format!(
            r#"
  <w:num w:numId="{num_id}">
    <w:abstractNumId w:val="1"/>
    <w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride>
    <w:lvlOverride w:ilvl="1"><w:startOverride w:val="1"/></w:lvlOverride>
    <w:lvlOverride w:ilvl="2"><w:startOverride w:val="1"/></w:lvlOverride>
    <w:lvlOverride w:ilvl="3"><w:startOverride w:val="1"/></w:lvlOverride>
  </w:num>"#
        ));
    }
    out.push_str("\n</w:numbering>\n");
    out
}

/// Returns `word/settings.xml` configuring Cambria Math and clean display math defaults.
pub fn settings_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
  <w:compat>
    <w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/>
  </w:compat>
  <m:mathPr>
    <m:mathFont m:val="Cambria Math"/>
    <m:brkBin m:val="before"/>
    <m:brkBinSub m:val="--"/>
    <m:smallFrac m:val="0"/>
    <m:dispDef/>
    <m:lMargin m:val="0"/>
    <m:rMargin m:val="0"/>
    <m:defJc m:val="centerGroup"/>
    <m:wrapIndent m:val="1440"/>
    <m:intLim m:val="subSup"/>
    <m:naryLim m:val="undOvr"/>
  </m:mathPr>
</w:settings>
"#
}
