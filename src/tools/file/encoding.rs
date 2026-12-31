// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashSet;
use std::sync::LazyLock;

use encoding_rs::Encoding;

const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

const PLAUSIBLE_SCORE: f64 = 0.5;

const WESTERN_MARGIN: f64 = 0.5;

const COMMON_HAN: &str = "的一是不了在人有我他这个们中来上大为和国地到以说时要就出会可也你对生能而子那得于着下自之年过发后作里用道行所然家种事成方多经么去法学如都同现当没动面起看定天分还进好小部其些主样理心她本前开但因只从想实日军者意无力它与长把机十民第公此已工使情明性知全三又关点正业外将两高间由问很最重并物手应战向头文体政美相见被利什二等产或新己制身果加西斯月话合回特代内信表化老给世位次度门任常先海通教儿原东声提立及比员解水名真论处走义各入几口认条平系气题活尔更别打女变四神总何电数安少报才结反受目太量再感建务做接必场件计管期市直德资命山金指克许统区保至队形社便空决治展马科司五基眼书非则听白却界达光放强即像难且权思王象完设式色路记南品住告类求据程北边死张该交规万取拉格望觉术领共确传师观清今切院让识候带导争运笑飞风步改收根干造言联持组每济车亲极林服快办议往元英士证近失转夫令准布始怎呢存未远叫台单影具罗字爱击流备兵连调深商算质团集百需价花党华城石级整府离况亚请技际约示复病息究线似官火断精满支视消越器容照须九增研写称企八功吗包片史委乎查轻易早曾除农找装广显吧阿李标谈吃图念六引历首医局突专费号尽另周较注语仅考落青随选列武红响虽推势参希古众构房半节土投某案黑维革划敌致陈律足态护七兴派孩验责营星够章音跟志底站严巴例防族供效续施留讲型料终答紧黄绝奇察母京段依批群项故按這個們來為國說時會對於著過發後裡種經麼學現當沒動進還從實軍無長與機業點關將兩間問頭體見產話東聲員處義認條題爾別變總電數報結務場計資統區隊書則聽達強難權設記類據邊張該規萬覺術領確傳師觀讓識帶導爭運飛風聯組濟車親極辦議證轉準單羅愛擊備調質團價黨華級離況亞請際約複線斷滿視須增寫稱圖歷醫專費號盡較註語僅選響雖勢參眾構節維劃敵陳態護興驗責營夠嚴續講終緊黃絕織錯誤獲檔庫徑應屬陣測試敗訊刪載儲執啟閉輸檢預函返错误获置配初缓目录模块组页按钮隐择编辑修添移除清判循环遍异志版依赖导渲染监听步同线程网络连断开送收解析格转码密签限认登册退账号邮箱址订单商品统报表搜索排序筛默值测试注释调用对象属性数组加载保存执行启动关闭打开输入输出检查验证默认缓存文件目录数据库模块组件页面按钮显示隐藏选择编辑修改添加移除清空判断循环遍历返回值异常日志调试版本依赖导入导出渲染事件监听回调异步同步线程进程内存网络连接断开发送接收解析格式转换编码解码加密解密签名权限认证登录注册退出密码账号邮箱手机地址订单商品价格数量总计支付统计报表图表搜索排序筛选分页函数参数错误获取设置用户配置初始化处理创建删除更新查询列表类型字符串方法注釋調用對象屬性陣列載入儲存執行啟動關閉打開輸入輸出檢查驗證預設快取檔案目錄資料庫模組元件頁面按鈕顯示隱藏選擇編輯修改新增移除清空判斷迴圈遍歷傳回值例外日誌除錯版本依賴匯入匯出渲染事件監聽回呼非同步執行緒行程記憶體網路連線中斷傳送接收解析格式轉換編碼解碼加密解密簽名權限認證登入註冊登出密碼帳號信箱手機地址訂單商品價格數量總計支付統計報表圖表搜尋排序篩選分頁函式參數錯誤取得設定使用者伺服器介面變數類別物件方法字串";

const COMMON_HANGUL: &str = "이다는의에하고을를가지한서로기도으사니자리수아대나정인어시일해적것들그전보게상부주만제경여있했장년과와요습우내성원동소문오생중개국위분무회화공거연신면계히마비용관학세실행방업구발당결모터및등데입출알저너말할된될때없같또더못안왜잘좀각날법본물선식통진감강단명반산설영외운음점조차처체최추치판평표품필합항현형호확활효후";

static COMMON_HAN_SET: LazyLock<HashSet<char>> = LazyLock::new(|| COMMON_HAN.chars().collect());

static COMMON_HANGUL_SET: LazyLock<HashSet<char>> =
    LazyLock::new(|| COMMON_HANGUL.chars().collect());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Legacy {
    Chinese,
    Big5,
    ShiftJis,
    EucKr,
    Western,
}

const LEGACY_ORDER: [Legacy; 5] = [
    Legacy::Chinese,
    Legacy::Big5,
    Legacy::ShiftJis,
    Legacy::EucKr,
    Legacy::Western,
];

impl Legacy {
    fn encoding(self) -> &'static Encoding {
        match self {
            Legacy::Chinese => encoding_rs::GBK,
            Legacy::Big5 => encoding_rs::BIG5,
            Legacy::ShiftJis => encoding_rs::SHIFT_JIS,
            Legacy::EucKr => encoding_rs::EUC_KR,
            Legacy::Western => encoding_rs::WINDOWS_1252,
        }
    }
}

struct LegacyDecode {
    kind: Legacy,
    text: String,
    score: f64,
}

pub fn is_probably_binary(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return false;
    }
    if decode_utf16_without_bom(bytes).is_some() {
        return false;
    }
    if bytes.contains(&0) {
        return true;
    }
    let sample_len = bytes.len().min(8192);
    if sample_len == 0 {
        return false;
    }
    let controls = bytes[..sample_len]
        .iter()
        .filter(|byte| matches!(byte, 0x01..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F | 0x7F))
        .count();
    controls.saturating_mul(100) > sample_len.saturating_mul(5)
}

fn decode_utf16_without_bom(bytes: &[u8]) -> Option<(String, &'static str)> {
    if bytes.len() < 4 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let pairs = bytes.len() / 2;
    let even_nuls = bytes.iter().step_by(2).filter(|byte| **byte == 0).count();
    let odd_nuls = bytes
        .iter()
        .skip(1)
        .step_by(2)
        .filter(|byte| **byte == 0)
        .count();
    let little_endian = odd_nuls.saturating_mul(100) >= pairs.saturating_mul(30)
        && even_nuls.saturating_mul(100) <= pairs.saturating_mul(5);
    let big_endian = even_nuls.saturating_mul(100) >= pairs.saturating_mul(30)
        && odd_nuls.saturating_mul(100) <= pairs.saturating_mul(5);
    if !little_endian && !big_endian {
        return None;
    }
    let text = decode_utf16_units(bytes, little_endian)?;
    Some((
        text,
        if little_endian {
            "UTF-16LE-NOBOM"
        } else {
            "UTF-16BE-NOBOM"
        },
    ))
}

fn decode_utf16_units(bytes: &[u8], little_endian: bool) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16(&units).ok()
}

pub fn is_utf8_label(label: &str) -> bool {
    label.eq_ignore_ascii_case("UTF-8") || label.eq_ignore_ascii_case("utf8")
}

fn latin1_points(cp: u32) -> i64 {
    match cp {
        0x00D7 | 0x00F7 => 1,
        0x00C0..=0x00FF => 2,
        _ => 1,
    }
}

fn char_points(kind: Legacy, c: char) -> i64 {
    let han_language = matches!(kind, Legacy::Chinese | Legacy::Big5 | Legacy::ShiftJis);
    if han_language && COMMON_HAN_SET.contains(&c) {
        return 4;
    }
    if kind == Legacy::EucKr && COMMON_HANGUL_SET.contains(&c) {
        return 4;
    }
    let western = kind == Legacy::Western;
    let cp = c as u32;
    match cp {
        0x0080..=0x009F => -4,
        0x00A0..=0x00FF => {
            if western {
                latin1_points(cp)
            } else {
                -1
            }
        }
        0x0100..=0x024F => {
            if western {
                1
            } else {
                -1
            }
        }
        0x0370..=0x04FF => {
            if western {
                -1
            } else {
                0
            }
        }
        0x02C6 | 0x02DC | 0x20AC | 0x2122 => 1,
        0x2000..=0x206F => 2,
        0x2190..=0x22FF | 0x2460..=0x24FF | 0x2500..=0x25FF | 0x2600..=0x26FF => {
            if western {
                -1
            } else {
                1
            }
        }
        0x3000..=0x303F => 2,
        0x3040..=0x309F => {
            if kind == Legacy::ShiftJis {
                3
            } else {
                0
            }
        }
        0x30A0..=0x30FF => {
            if kind == Legacy::ShiftJis {
                2
            } else {
                0
            }
        }
        0x3400..=0x4DBF => -2,
        0x4E00..=0x9FFF => {
            if kind == Legacy::EucKr {
                0
            } else {
                1
            }
        }
        0xAC00..=0xD7A3 => {
            if kind == Legacy::EucKr {
                2
            } else {
                -2
            }
        }
        0xE000..=0xF8FF => -4,
        0xF900..=0xFAFF => -2,
        0xFE30..=0xFE4F => 0,
        0xFF01..=0xFF5E => 2,
        0xFF61..=0xFF9F => -2,
        0xFFE0..=0xFFE6 => 1,
        _ => -1,
    }
}

fn plausibility(kind: Legacy, text: &str) -> f64 {
    let mut points = 0i64;
    let mut units = 0i64;
    let mut run = 0i64;
    for c in text.chars() {
        if c.is_ascii() {
            if kind == Legacy::Western && run >= 3 {
                points -= 2 * (run - 2);
            }
            run = 0;
            continue;
        }
        run += 1;
        units += 1;
        points += char_points(kind, c);
    }
    if kind == Legacy::Western && run >= 3 {
        points -= 2 * (run - 2);
    }
    if units == 0 {
        return 0.0;
    }
    points as f64 / units as f64
}

fn best_legacy_decode(bytes: &[u8]) -> Option<LegacyDecode> {
    let mut best_cjk: Option<LegacyDecode> = None;
    let mut western: Option<LegacyDecode> = None;
    for kind in LEGACY_ORDER {
        let (text, had_errors) = kind.encoding().decode_without_bom_handling(bytes);
        if had_errors {
            continue;
        }
        let score = plausibility(kind, &text);
        let candidate = LegacyDecode {
            kind,
            text: text.into_owned(),
            score,
        };
        if kind == Legacy::Western {
            western = Some(candidate);
        } else if best_cjk.as_ref().is_none_or(|best| score > best.score) {
            best_cjk = Some(candidate);
        }
    }
    match (best_cjk, western) {
        (Some(cjk), Some(latin)) => {
            if latin.score > cjk.score + WESTERN_MARGIN {
                Some(latin)
            } else {
                Some(cjk)
            }
        }
        (Some(cjk), None) => Some(cjk),
        (None, latin) => latin,
    }
}

fn encodes_exactly(encoding: &'static Encoding, text: &str, bytes: &[u8]) -> bool {
    let (encoded, _, had_errors) = encoding.encode(text);
    !had_errors && encoded.as_ref() == bytes
}

fn round_trip_label(kind: Legacy, text: &str, bytes: &[u8]) -> Option<&'static str> {
    let primary = kind.encoding();
    if encodes_exactly(primary, text, bytes) {
        return Some(primary.name());
    }
    if kind == Legacy::Chinese && encodes_exactly(encoding_rs::GB18030, text, bytes) {
        return Some(encoding_rs::GB18030.name());
    }
    None
}

pub fn decode_best_effort(bytes: &[u8]) -> (String, &'static str) {
    if let Some((enc, _bom_len)) = Encoding::for_bom(bytes) {
        let (cow, _, _had_errors) = enc.decode(bytes);
        let label = if enc == encoding_rs::UTF_8 {
            "UTF-8-BOM"
        } else {
            enc.name()
        };
        return (cow.into_owned(), label);
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        return (text.to_string(), "UTF-8");
    }
    if let Some(decoded) = decode_utf16_without_bom(bytes) {
        return decoded;
    }
    if let Some(best) = best_legacy_decode(bytes) {
        let label = round_trip_label(best.kind, &best.text, bytes)
            .unwrap_or_else(|| best.kind.encoding().name());
        return (best.text, label);
    }

    (String::from_utf8_lossy(bytes).into_owned(), "UTF-8")
}

fn invalid_data(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

pub fn decode_for_edit(bytes: &[u8]) -> std::io::Result<(String, &'static str)> {
    if let Some((enc, _)) = Encoding::for_bom(bytes) {
        let (text, _, had_errors) = enc.decode(bytes);
        if had_errors {
            return Err(invalid_data(format!(
                "file starts with a {} byte-order mark but contains invalid byte sequences; \
                 refusing to rewrite it as text",
                enc.name()
            )));
        }
        let label = if enc == encoding_rs::UTF_8 {
            "UTF-8-BOM"
        } else {
            enc.name()
        };
        return Ok((text.into_owned(), label));
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok((text.to_string(), "UTF-8"));
    }
    if let Some(decoded) = decode_utf16_without_bom(bytes) {
        return Ok(decoded);
    }
    let Some(best) = best_legacy_decode(bytes) else {
        return Err(invalid_data(
            "file is not valid UTF-8/UTF-16 and does not decode cleanly as GBK, GB18030, Big5, \
             Shift_JIS, EUC-KR or windows-1252; refusing to rewrite it. Pass `encoding` with \
             the file's real encoding (e.g. \"EUC-JP\", \"ISO-8859-2\") to edit it."
                .to_string(),
        ));
    };
    let guess = best.kind.encoding().name();
    if best.score < PLAUSIBLE_SCORE {
        return Err(invalid_data(format!(
            "cannot determine this file's text encoding reliably (best guess {guess}, low \
             confidence); refusing to rewrite it. Pass `encoding` (e.g. \"GBK\", \"Big5\", \
             \"Shift_JIS\", \"EUC-KR\", \"windows-1252\") to edit it explicitly."
        )));
    }
    match round_trip_label(best.kind, &best.text, bytes) {
        Some(label) => Ok((best.text, label)),
        None => Err(invalid_data(format!(
            "file decodes as {guess}, but re-encoding it would not reproduce the original bytes \
             exactly (it contains sequences the {guess} encoder cannot write back); refusing to \
             rewrite it to avoid corrupting untouched text. Pass `encoding` if a different \
             encoding is correct."
        ))),
    }
}

pub fn canonical_encoding_label(label: &str) -> Result<&'static str, String> {
    let trimmed = label.trim();
    let lowered = trimmed.to_ascii_lowercase();
    let compact: String = lowered
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .collect();
    match compact.as_str() {
        "utf8" => return Ok("UTF-8"),
        "utf8bom" | "utf8sig" | "utf8withbom" => return Ok("UTF-8-BOM"),
        "utf16" | "utf16le" | "ucs2" | "ucs2le" | "unicode" => return Ok("UTF-16LE"),
        "utf16be" | "ucs2be" => return Ok("UTF-16BE"),
        "utf16lenobom" => return Ok("UTF-16LE-NOBOM"),
        "utf16benobom" => return Ok("UTF-16BE-NOBOM"),
        _ => {}
    }
    let resolved = Encoding::for_label(trimmed.as_bytes())
        .or_else(|| Encoding::for_label(lowered.replace('_', "-").as_bytes()))
        .or_else(|| Encoding::for_label(lowered.replace(' ', "").as_bytes()));
    match resolved {
        Some(enc) if enc == encoding_rs::UTF_8 => Ok("UTF-8"),
        Some(enc) if enc == encoding_rs::UTF_16LE => Ok("UTF-16LE"),
        Some(enc) if enc == encoding_rs::UTF_16BE => Ok("UTF-16BE"),
        Some(enc) if enc == encoding_rs::REPLACEMENT => Err(format!(
            "encoding '{trimmed}' cannot be decoded or written safely; use the file's actual \
             encoding label"
        )),
        Some(enc) => Ok(enc.name()),
        None => Err(format!(
            "unknown encoding '{trimmed}'. Use a standard label such as UTF-8, UTF-8-BOM, \
             UTF-16LE, UTF-16BE, GBK, GB18030, Big5, Shift_JIS, EUC-JP, EUC-KR or windows-1252"
        )),
    }
}

pub fn decode_for_edit_with(
    bytes: &[u8],
    encoding_override: Option<&str>,
) -> std::io::Result<(String, &'static str)> {
    let Some(requested) = encoding_override.map(str::trim).filter(|s| !s.is_empty()) else {
        return decode_for_edit(bytes);
    };
    let label = canonical_encoding_label(requested)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    match label {
        "UTF-8" | "UTF-8-BOM" => {
            let (body, had_bom) = match bytes.strip_prefix(&UTF8_BOM) {
                Some(rest) => (rest, true),
                None => (bytes, false),
            };
            let text = std::str::from_utf8(body).map_err(|e| {
                invalid_data(format!(
                    "file is not valid UTF-8 (invalid byte sequence at offset {}); pass the \
                     file's real encoding instead",
                    e.valid_up_to() + if had_bom { UTF8_BOM.len() } else { 0 }
                ))
            })?;
            let label = if had_bom || label == "UTF-8-BOM" {
                "UTF-8-BOM"
            } else {
                "UTF-8"
            };
            Ok((text.to_string(), label))
        }
        "UTF-16LE" | "UTF-16LE-NOBOM" | "UTF-16BE" | "UTF-16BE-NOBOM" => {
            let little_endian = label.starts_with("UTF-16LE");
            let bom: [u8; 2] = if little_endian { [0xFF, 0xFE] } else { [0xFE, 0xFF] };
            let (body, had_bom) = match bytes.strip_prefix(&bom) {
                Some(rest) => (rest, true),
                None => (bytes, false),
            };
            let text = decode_utf16_units(body, little_endian).ok_or_else(|| {
                invalid_data(format!(
                    "file is not valid {} (odd length or unpaired surrogates); pass the file's \
                     real encoding instead",
                    if little_endian { "UTF-16LE" } else { "UTF-16BE" }
                ))
            })?;
            let resolved = match (little_endian, had_bom) {
                (true, true) => "UTF-16LE",
                (true, false) => "UTF-16LE-NOBOM",
                (false, true) => "UTF-16BE",
                (false, false) => "UTF-16BE-NOBOM",
            };
            Ok((text, resolved))
        }
        other => {
            let Some(enc) = Encoding::for_label(other.as_bytes()) else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unsupported encoding '{other}'"),
                ));
            };
            let (text, had_errors) = enc.decode_without_bom_handling(bytes);
            if had_errors {
                return Err(invalid_data(format!(
                    "file contains byte sequences that are not valid {}; check the encoding \
                     name",
                    enc.name()
                )));
            }
            if !encodes_exactly(enc, &text, bytes) {
                return Err(invalid_data(format!(
                    "decoding the file as {} does not round-trip to the original bytes; \
                     refusing to rewrite it to avoid corrupting untouched text",
                    enc.name()
                )));
            }
            Ok((text.into_owned(), enc.name()))
        }
    }
}

pub fn detect_label(bytes: &[u8]) -> &'static str {
    let (_text, label) = decode_best_effort(bytes);
    label
}

pub fn encode_with_label(label: &str, text: &str) -> Option<Vec<u8>> {
    if is_utf8_label(label) {
        return Some(text.as_bytes().to_vec());
    }
    if label.eq_ignore_ascii_case("UTF-8-BOM") {
        let mut out = Vec::with_capacity(UTF8_BOM.len() + text.len());
        out.extend_from_slice(&UTF8_BOM);
        out.extend_from_slice(text.as_bytes());
        return Some(out);
    }
    if label.eq_ignore_ascii_case("UTF-16LE") {
        let mut out = Vec::with_capacity(2 + text.len() * 2);
        out.extend_from_slice(&[0xFF, 0xFE]);
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        return Some(out);
    }
    if label.eq_ignore_ascii_case("UTF-16LE-NOBOM") {
        let mut out = Vec::with_capacity(text.len() * 2);
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        return Some(out);
    }
    if label.eq_ignore_ascii_case("UTF-16BE") {
        let mut out = Vec::with_capacity(2 + text.len() * 2);
        out.extend_from_slice(&[0xFE, 0xFF]);
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_be_bytes());
        }
        return Some(out);
    }
    if label.eq_ignore_ascii_case("UTF-16BE-NOBOM") {
        let mut out = Vec::with_capacity(text.len() * 2);
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_be_bytes());
        }
        return Some(out);
    }
    let enc = Encoding::for_label(label.as_bytes())?;
    let (cow, _, had_errors) = enc.encode(text);
    if had_errors {
        return None;
    }
    Some(cow.into_owned())
}
