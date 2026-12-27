//! 歌名乱码的修复。
//!
//! 老的 MP3 和 MIDI 常把 GBK、Big5、Shift_JIS、EUC-KR 和俄文、希腊文的字节当成西欧文字存进
//! 标签，读出来是“ÖÜ½ÜÂ×”这样。后端按标签写的编码原样解，每个字节对应一个字符，所以能还原
//! 字节再认一遍。
//!
//! 认的办法：用每种编码都解一遍，看哪个最像人写的。歌名很短，光看解不解得通分不出来（韩文的
//! 字节当 GBK 也全是汉字），所以看常用字：常用的加分，生僻的扣分。

use std::collections::HashSet;
use std::sync::LazyLock;

use encoding_rs::{BIG5, EUC_KR, Encoding, GB18030, SHIFT_JIS, WINDOWS_1251, WINDOWS_1253};

/// 最常用的汉字，简体和繁体都有；歌名里常见的也在内。
const HAN: &str = "凉涼的一是了我不人在他有这个上们来到时大地为子中你说生国年着就那和要她出也得里后自以会家可\
下而过天去能对小多然于心学么之都好看起发当没成只如事把还用第样道想作种开美总从无情己面最女但现前些所同日手\
又行意动方期它头经长儿回位分爱老因很给名法间斯知世什两次使身者被高已亲其进此话常与活正感见明问力理尔点文几\
定本公特做外孩相西果走将月十实向声车全信重三机工物气每并别真打太新比才便夫再书部水像眼等体却加电主界门利海\
受听表德少克代员许先口由死安写性马光白或住难望教命花结乐色更拉东神记处让母父应直字场平报友关放至张认接告入\
笑内英军候民岁往何度山觉路带万男边风解叫任金快原吃妈变通师立象数四失满战远格士音轻目条呢病始达深完今提求清\
王化空业思切怎非找片罗钱语元喜曾离飞科言干流欢约各即指合反题必该论交终林请医晚制球决传画保读运及则房早院量\
苦火布品近坐产答星精视五连司巴奇管类未朋且婚台夜青北队久乎越观落尽形影红爸百令周识步希亚术留市半热送兴造谈\
容极随演收首根讲整式取照办强石古华拿计您装似足双妻尼转诉米称丽客南领节衣站黑刻统断福城故历惊脸选包紧争另建\
维绝树系伤示愿持千史谁准联妇纪基买志静阿诗独复痛消社算义竟确酒需单治卡幸兰念举仅钟怕共毛句息功官待究跟穿室\
易游程号居考突皮哪费倒价图具刚脑永歌响商礼细专黄块脚味灵改据般破引食仍存众注笔甚某沉血备习校默务土微娘须试\
怀料调广苏显赛查密议底列富梦错座参八除跑亮假印设线温虽掉京初养香停际致阳纸李纳验助激够严证帝饭忘趣支春集丈\
木研班普导顿睡展跳获艺六波察群皇段急庭创区奥器谢弟店否害草排背止组州朝封睛板角况曲馆育忙质河续哥呼若推境遇\
雨标姐充围案伦护冷警贝著雪索剧啊船险烟依斗值帮汉慢佛肯闻唱沙局伯族低玩资屋击速顾泪洲团圣旁堂兵七露园牛哭旅\
街劳型烈姑陈莫鱼异抱宝权鲁简态级票怪寻杀律胜份汽右洋范床舞秘午登楼贵吸责例追较职属渐左录丝牙党继托赶章智冲\
叶胡吉卖坚喝肉遗救修松临藏担戏善卫药悲敢靠伊村戴词森耳差短祖云规窗散迷油旧适乡架恩投弹铁博雷府压超负勒杂醒\
洗采毫嘴毕九冰既状乱景席珍童顶派素脱农疑练野按犯拍征坏骨余承置彩灯巨琴免环姆暗换技翻束增忍餐洛塞缺忆判欧层\
付阵玛批岛项狗休懂武革良恶恋委拥娜妙探呀营退摇弄桌熟诺宣银势奖宫忽套康供优课鸟喊降夏困刘罪亡鞋健模败伴守挥\
鲜财孤枪禁恐伙杰迹妹遍盖副坦牌江顺秋萨菜划授归浪凡预雄升碎编典袋莱含盛济蒙棋端腿招释介烧误\
這個們來時為說國著裡後會過對學麼發當沒還樣種開總從無現動頭經長兒間兩使親進與話見問爾點幾實將聲車機氣別書體\
卻電門聽員許寫馬難結樂東處讓應場報關張認風軍歲萬邊覺帶變師數滿戰遠輕條達業羅錢語離飛幹歡約題論終請醫製決傳\
畫運則產視連類檯隊觀盡紅週識亞術熱興極隨講辦強華計裝雙轉訴稱麗領節黑統斷歷驚臉選緊爭維絕樹傷願誰準聯婦紀買\
詩獨復義確單蘭舉僅鐘號圖剛腦費價響禮細專塊靈據眾筆備習務懷調廣蘇顯賽夢錯座參線溫雖養際陽紙納驗夠嚴證飯導頓\
獲藝創區奧謝組館質續標圍倫護貝劇險煙幫漢聞擊顧淚團聖園勞陳魚異寶權魯簡態級尋殺勝範樓貴責較職屬漸錄絲黨繼趕\
衝葉賣堅遺臨擔戲衛藥詞雲規舊適鄉彈鐵壓負雜採畢亂頂農練壞餘燈環憶歐層陣瑪島項懂惡戀擁妙營搖諾銀勢獎宮優課鳥\
鮮財槍傑跡蓋牌順薩劃歸預編萊濟釋誤燒愛夠裏妳您姊祝媽爺君桃梅菊蓮桂兔貓豬鼠龍虎蛇鳳鶴燕蝶珠玉翠碧蒼茫霧霜露虹\
桜涙恋歌恥君僕俺私彼達声夢空風海星夜朝昼春秋冬雪雨虹光影翼羽旅道街駅町国会話伝説戦闘炎氷剣魔王姫\
赵孙吴郑冯褚蒋沈韩杨朱秦吕施孔曹魏陶姜邹喻潘葛彭郎韦昌苗凤俞袁柳鲍唐廉岑薛贺倪汤郝邬傅卞齐伍孟穆萧尹\
姚邵汪祁狄臧宋庞熊舒屈董梁杜阮蓝季贾颜郭徐邱骆蔡田凌霍卢丁邓洪崔龚裴陆荣翁侯宁甘龙黎赖卓乔谭柴瞿阎艾\
廖耿寇蔚库聂晁敖辛饶趙孫吳鄭馮蔣瀋韓楊呂鄒韋賀湯鄔於齊黃蕭龐樑藍賈顏駱盧鄧龔陸榮劉賴喬譚閻聶饒遊鄺鍾\
莊馥甄綠芳芬菁萍莉娟婷婧嫣嬌娇倩雅雯霞霖薇蕾蓉芸芷茜茹荷莹瑩琪琳瑶瑤瑜璇璐珊珮佩玲琦琬瑞璋瑋玮杏桐梓\
楠榕樺桦沛泽澤浩淑淳涵渊淵湘滢瀅灏灝炜煒烨燁焕煥熙燦灿轩軒辉輝逸遥遙郁鈺钰銘铭鋒锋鑫錦锦霆靖韻韵頤颐\
飒颯飄飘驰馳騰腾鴻鸿鵬鹏麟黛宇宏宜宛宸寒寧屏岚嵐峰峻嵩巍帆弘彤彦彬怡恒恬悅悦惠慈慧懿昊昕昭晓曉晖暉晨\
晴暖暢畅曼朗柏栋棟柔欣歆毅洁潔津浙涛濤淇渝漪潇瀟澄皓盈睿祥禎祯秀秉竹筠粤粵紫絢绚綺绮縈萦翔翰聪聰胤航\
艳豔艷芙苑茵莎菱萌萱葵蔓薔蔷袖裳誠诚詠咏謙谦賢贤逍邦郡雁雋隽韶馨駿骏魂魄魅醉杯愁憂忧怨恨痴癡癫癲狂哀\
憐怜惜慕吻牽牵挽聚逢緣缘债債孽咒誓盟谎謊騙骗瞒瞞叛罚罰赎贖渡沦淪墜坠零寂寞悄喧嚣囂浮伏漂泊徘徊彷徨惘\
惆怅悵痕滴涟漣湖溪泉瀑潮汐礁岸滩灘漠绿荒峡谷峽嶺岭巅巔崖壁霓暮昏拂晌";

/// 最常用的谚文音节。
const HANGUL: &str = "이다는에의가고을하한지로기도리나어사은그라있대서아니자인를시것수여들게보정일장해전구과부상제\
주만거스모우면성원조러마와되미생동무경실바관으문신소안말적간물국각당없중공계치세때개트비년발\
방던오화려유연회체용통선행절교운내데였했었학심히진결본명음같랑너별밤꽃길눈빛못날더위저재차람\
양산잘터파울죽봄름혼걸처김광석좋벚엔딩겁쟁즈버후흰곡곳권귀균극글금긴깊까깨꺼꼭꾸꿈끝끼낌낮넌\
넘네녀노녹놀농높놓누뉴늘늦님단달담답댄덕덤덩델독돈돌둘뒤드득든듯등디딸땅떠떤또뜨뜻란랍래략량\
런럼레력련렬렸령론료룡루류률륙르른릉린림립링막많망맞매맥머먹멀멈메며몇몸몰몽묘묵묻므민믿밀밑\
박밖반받밝배백뱀번벌범법벗베벨벽변병복볼봉북분불붉브블빈빠빨뿐뿔살삶삼새색샘샤섬섯센셔셜속손\
송솔쇼숙순술숨숲쉬슈슬습승식싫싶싸써쓰씨씩악않알앞애액야약얀억언얼엄업엇엉엘엠역열염엽영예옛\
옥온올옷완왕왜외왼요욕욱움웃워월웨육윤응익읽잃임입잇잊잎작잔잠잡잭점접져족존졸종좌죄준줄즉즐\
즘증직질짐집짓징짜짝째쪽찌착찬찮찰참창찾채책천철첫청쳐초촉촌총최추축춘출춤충취츠층친칠침카칸\
칼캐커컨컬컴케켜코콘콜쿠퀸크큰클키킬킴타탁탄탈탐태택탱턴털텅테텔텐토톤톱투특튼틀티틱팀판팔패\
팽퍼페펜편펼평폐포폭폴표푸풀품풍퓨프플피픽필할함합핫항핵향허헌험헤헬혀혁현혈협형혜호혹홀홍확\
환활황획횡효훈휘휴흐흑흔흘흙흥흩희힌힐힘강갈감갑값갔갖객갤갱걱건걷검겉겐겨격견겸곁골곱괜괴군\
굴굶굽궁궐규근긋긍깃깔깡깜깝껏껴꽁꽂꽤꾼꿀끄끈끊끌끓남낡납낫냄냈냉냐넉널넣넷녕빅뱅빙팝랩펑뮤싱\
윙샷컷믹렌첸잼럽큐밴뷰캔핏팬힙엑핑";

static USUAL: LazyLock<HashSet<char>> =
    LazyLock::new(|| HAN.chars().chain(HANGUL.chars()).collect());

/// 解出来的像不像；负的不像。
fn plausible(e: &'static Encoding, s: &str) -> f32 {
    let mut score = 0.0;
    let katakana = |c: Option<&char>| c.is_some_and(|c| matches!(c, '\u{30A1}'..='\u{30FC}'));
    // 常用字一段里反复出现也只值那么多，太长的不用全看。
    let chars: Vec<char> = s.chars().take(2000).collect();
    for (i, &c) in chars.iter().enumerate() {
        let alone = |i: usize| {
            !katakana(chars.get(i + 1)) && !katakana(i.checked_sub(1).and_then(|i| chars.get(i)))
        };
        score += match u32::from(c) {
            0x00..=0x7F => 0.0,
            // 全角的标点、字母，和名字里的间隔号。
            0x3000..=0x3020 | 0x30FB | 0x30FC | 0xFF01..=0xFF5E | 0xB7 | 0x2010..=0x2026 => 0.3,
            // 片假名都是整个的词，单个夹在汉字中间的多半不是日文；“ノ”“ヶ”除外。
            0x30A1..=0x30FA if alone(i) && !matches!(c, 'ノ' | 'ヶ' | 'ケ') => -0.5,
            0x3040..=0x30FF => 1.5,
            0x4E00..=0x9FFF | 0xAC00..=0xD7A3 if USUAL.contains(&c) => 2.0,
            0x4E00..=0x9FFF | 0xAC00..=0xD7A3 => {
                let mut one = [0; 4];
                let (b, ..) = e.encode(c.encode_utf8(&mut one));
                let (lead, next) = (b[0], b.get(1).copied().unwrap_or(0));
                // 各编码里排在前面的一半是常用的，后来补进去的生僻。
                let common = if e == BIG5 {
                    lead <= 0xC6
                } else if e == SHIFT_JIS {
                    lead <= 0x97
                } else if e == EUC_KR {
                    (0xB0..=0xC8).contains(&lead) && next >= 0xA1
                } else {
                    (0xB0..=0xD7).contains(&lead) && next >= 0xA1
                };
                if common { 0.2 } else { -1.5 }
            }
            _ => -2.0,
        };
    }
    score
}

/// 只有几十个字母的文字：俄文、希腊文。字母挨着字母，大写只在词头或全是大写，常见的字母多。
fn letters(s: &str, own: std::ops::RangeInclusive<char>, common: &str) -> f32 {
    let mut score = 0.0;
    for w in s.split(|c: char| c.is_ascii_whitespace() || c.is_ascii_punctuation()) {
        let n = w.chars().filter(|c| own.contains(c)).count();
        let total = w.chars().filter(|c| !c.is_ascii_digit()).count();
        if n == 0 {
            // 别的西文、引号破折号不算好也不算坏；怪符号不会单独出现。
            score -= w.chars().filter(|c| !c.is_ascii()).count() as f32 * 0.5;
            continue;
        }
        // 两种字母不会混在一个词里。
        score -= (total - n) as f32 * 1.5;
        let mut chars = w.chars();
        let head = chars.next();
        let upper = chars.clone().filter(|c| c.is_uppercase()).count();
        let lower = chars.filter(|c| c.is_lowercase()).count();
        if upper > 0 && (lower > 0 || head.is_some_and(char::is_lowercase)) {
            score -= 2.0 * upper as f32;
        }
        let usual = w
            .to_lowercase()
            .chars()
            .filter(|c| common.contains(*c))
            .count();
        score += usual as f32 * 0.9 + (n - usual.min(n)) as f32 * 0.1;
    }
    score
}

/// 本来就是西欧文字的话有多像：带附加符号的字母夹在普通字母中间，很少两个连着。
fn western(s: &str) -> f32 {
    let chars: Vec<char> = s.chars().take(4000).collect();
    let mut score = 0.0;
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii() {
            continue;
        }
        let near = |c: Option<&char>| c.is_some_and(char::is_ascii_alphabetic);
        let left = i.checked_sub(1).and_then(|i| chars.get(i));
        let right = chars.get(i + 1);
        let small = |c: Option<&char>| c.is_some_and(|c| !c.is_ascii() && c.is_lowercase());
        // “Größe”：两个连着，外面都是普通字母。
        let pair = c.is_lowercase()
            && (small(right) && near(left) && near(chars.get(i + 2))
                || small(left) && near(right) && near(i.checked_sub(2).and_then(|i| chars.get(i))));
        score += match c {
            _ if pair => 0.3,
            // 弯引号、破折号、省略号，和空格。
            // “It’s”“Don’t”。
            '\u{92}' if near(left) && near(right) => 2.5,
            '\u{91}'..='\u{94}' | '\u{96}' | '\u{97}' | '\u{85}' | '\u{A0}' => 0.3,
            '\u{80}'..='\u{9F}'
                if !matches!(
                    c,
                    '\u{8A}' | '\u{8C}' | '\u{8E}' | '\u{9A}' | '\u{9C}' | '\u{9E}'
                ) =>
            {
                -2.0
            }
            _ if !(c.is_alphabetic() || matches!(c, '\u{80}'..='\u{9F}')) => {
                if left.is_none_or(|c| *c == ' ') || right.is_none_or(|c| *c == ' ') {
                    -0.3
                } else {
                    -1.5
                }
            }
            _ if left.is_some_and(|c| !c.is_ascii()) || right.is_some_and(|c| !c.is_ascii()) => {
                -1.0
            }
            _ if near(left) || near(right) => 1.2,
            // 单独的“à”“É”。
            _ => 0.6,
        };
    }
    score
}

/// 按 UTF-8 解得通的有多像真的 UTF-8：两个字节一个字的，别的编码也可能碰巧解得通
/// （GBK 的“薛之谦”），三个字节的碰不上。
fn utf8(s: &str) -> f32 {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_ascii()).collect();
    let near = |c: char| s.contains(c) && s.chars().any(|c| c.is_ascii_alphabetic());
    let mut score = 0.0;
    for &c in &chars {
        score += match c {
            '\u{A0}'..='\u{FF}' => 2.5,
            // 波兰文、捷克文这些的字母，夹在普通字母里。
            '\u{100}'..='\u{17F}' if near(c) => 2.5,
            '\u{370}'..='\u{3FF}' | '\u{400}'..='\u{45F}' => 1.5,
            '\u{5D0}'..='\u{5EA}' | '\u{620}'..='\u{64A}' => 1.5,
            '\u{80}'..='\u{7FF}' => -1.0,
            _ => 4.0,
        };
    }
    score
}

/// 这几段文字（同一个文件里的，多半是同一种编码）本来是哪种编码；就是西欧文字、认不准的
/// 是 `None`。
fn detect(parts: &[Vec<u8>]) -> Option<&'static Encoding> {
    let all = parts.join(&b'\n');
    let latin: String = all.iter().map(|&b| char::from(b)).collect();
    let mine = match ariadne_lang::current().tag {
        t if t.starts_with("zh-T") => BIG5,
        t if t.starts_with("zh") => GB18030,
        "ja" => SHIFT_JIS,
        "ko" => EUC_KR,
        "ru" | "uk" => WINDOWS_1251,
        _ => encoding_rs::WINDOWS_1252,
    };
    let mut best = (None, western(&latin) + 0.5);
    if let Ok(t) = std::str::from_utf8(&all) {
        best = best_of(best, (Some(encoding_rs::UTF_8), utf8(t) + 1.0));
    }
    for e in [GB18030, BIG5, SHIFT_JIS, EUC_KR, WINDOWS_1251, WINDOWS_1253] {
        let Some(t) = e.decode_without_bom_handling_and_without_replacement(&all) else {
            continue;
        };
        let score = if e == WINDOWS_1251 {
            letters(&t, '\u{400}'..='\u{45F}', "оеаинтсрвлкмдпу")
        } else if e == WINDOWS_1253 {
            letters(&t, '\u{386}'..='\u{3CE}', "αοιετσνηυρπκμλάέίόή")
        } else {
            plausible(e, &t)
        };
        // 分不出来时，多半是界面的那种语言。
        let score = score + if e == mine { 1.0 } else { 0.0 };
        best = best_of(best, (Some(e), score));
    }
    best.0
}

type Guess = (Option<&'static Encoding>, f32);

/// 哪个更像；不像话的不要。
fn best_of(a: Guess, b: Guess) -> Guess {
    if b.1 > a.1.max(0.0) { b } else { a }
}

/// 每个字符当成一个字节；本来就解对了的（有别的字）、用不着认的是 `None`。
fn raw(s: &str) -> Option<Vec<u8>> {
    if s.is_ascii() {
        return None;
    }
    s.chars()
        .map(|c| u8::try_from(u32::from(c)).ok())
        .collect::<Option<Vec<u8>>>()
}

/// 看得懂的文字；认不准的原样返回。
pub fn readable(s: &str) -> String {
    Tongue::of([s]).read(s)
}

/// 一个文件里的文字用的编码。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tongue(Option<&'static Encoding>);

impl Tongue {
    /// 歌名、歌手、专辑名放在一起看，比一个个看准。
    pub fn of<'a>(parts: impl IntoIterator<Item = &'a str>) -> Tongue {
        let parts: Vec<Vec<u8>> = parts.into_iter().filter_map(raw).collect();
        Tongue((!parts.is_empty()).then(|| detect(&parts)).flatten())
    }

    pub fn read(self, s: &str) -> String {
        let Some(b) = raw(s) else { return s.to_owned() };
        let t = self
            .0
            .and_then(|e| e.decode_without_bom_handling_and_without_replacement(&b));
        t.map_or_else(|| s.to_owned(), |t| t.into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 把文字按 `e` 存成字节，再当西欧文字读出来。
    fn garble(e: &'static Encoding, s: &str) -> String {
        let (b, _, lost) = e.encode(s);
        assert!(!lost, "{s}");
        b.iter().map(|&b| char::from(b)).collect()
    }

    #[test]
    fn repairs_garbled_names() {
        let all: [(&'static Encoding, &[&str]); 6] = [
            (
                GB18030,
                &[
                    "青花瓷",
                    "周杰伦",
                    "爱",
                    "01 月亮代表我的心 (Live)",
                    "爱 (Live)",
                    "后来",
                    "刘若英",
                    "我等你",
                    "愛在深秋",
                    "陳奕迅",
                    "十年",
                    "红豆",
                    "王菲",
                    "海阔天空",
                    "光辉岁月",
                    "半壶纱",
                    "消愁",
                    "毛不易",
                    "平凡之路",
                    "晴天",
                    "稻香",
                    "张学友",
                    "吻别",
                    "江南",
                    "林俊杰",
                    "南山南",
                    "董小姐",
                    "成都",
                    "赵雷",
                    "贝加尔湖畔",
                    "李健",
                    "匆匆那年",
                    "一剪梅",
                    "难忘今宵",
                    "二泉映月",
                    "邓紫棋",
                    "薛之谦",
                    "演员",
                    "凉凉",
                    "默",
                    "那英",
                    "孙燕姿",
                    "遇见",
                    "菊花台",
                ],
            ),
            (
                BIG5,
                &[
                    "後來的我們",
                    "五月天",
                    "我等你的時候",
                    "月亮代表我的心",
                    "鄧麗君",
                    "小幸運",
                    "田馥甄",
                    "倔強",
                    "突然好想你",
                    "愛在深秋",
                    "十年",
                    "陳奕迅",
                    "海闊天空",
                    "張惠妹",
                    "聽海",
                    "小情歌",
                    "蘇打綠",
                ],
            ),
            (
                SHIFT_JIS,
                &[
                    "さくら",
                    "残酷な天使のテーゼ",
                    "千本桜",
                    "宇多田ヒカル",
                    "さよならの夏",
                    "米津玄師",
                    "夜に駆ける",
                    "津軽海峡・冬景色",
                    "君の名は。",
                    "中島みゆき",
                    "糸",
                    "紅蓮華",
                    "世界に一つだけの花",
                    "上を向いて歩こう",
                    "坂本九",
                ],
            ),
            (
                EUC_KR,
                &[
                    "사랑했지만",
                    "김광석",
                    "강남스타일",
                    "방탄소년단",
                    "좋은 날",
                    "아이유",
                    "벚꽃 엔딩",
                    "거리에서",
                    "서른 즈음에",
                    "가시나무",
                    "조성모",
                    "눈물",
                    "그대 내게 다시",
                    "이문세",
                    "붉은 노을",
                    "소녀시대",
                    "다시 만난 세계",
                    "거짓말",
                    "총 맞은 것처럼",
                    "백지영",
                    "흩어진 나날들",
                ],
            ),
            (
                WINDOWS_1251,
                &[
                    "Группа крови",
                    "Кино",
                    "Звезда по имени Солнце",
                    "Катюша",
                    "ДДТ - Осень",
                    "Подмосковные вечера",
                ],
            ),
            (WINDOWS_1253, &["Καλημέρα", "Ζορμπάς", "Μίκης Θεοδωράκης"]),
        ];
        let mut wrong = Vec::new();
        for (e, names) in all {
            for s in names {
                let r = readable(&garble(e, s));
                if r != *s {
                    wrong.push(format!("{}：{s} → {r}", e.name()));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        let utf8: String = "晴天".bytes().map(char::from).collect();
        assert_eq!(readable(&utf8), "晴天");
        for s in [
            "Été",
            "Ångström",
            "Žižkov",
            "Кино",
            "Μίκης",
            "שלום",
            "الحب",
            "사랑",
        ] {
            let twice: String = s.bytes().map(char::from).collect();
            assert_eq!(readable(&twice), s);
        }
    }

    #[test]
    fn leaves_real_text_alone() {
        for s in [
            "Hello",
            "Motörhead",
            "Été",
            "Été à Noël",
            "Größe",
            "Sigur Rós – Ágætis byrjun",
            "It\u{92}s Don\u{92}t",
            "Beyoncé",
            "Björk Guðmundsdóttir",
            "Für Elise",
            "¿Dónde está?",
            "São Paulo – Canção do Mar",
            "Dvořák",
            "Señorita",
            "Naïve",
            "déjà vu",
            "Blå øjne",
            "Mötley Crüe",
            "Queensrÿche",
            "½ Man",
            "20° West",
            "© 2004",
            "晴天",
            "さくら",
        ] {
            assert_eq!(readable(s), s);
        }
    }

    /// 单看歌名认不准的，和歌手、专辑名一起看。
    #[test]
    fn one_file_one_encoding() {
        // “봄날”单看也是“航朝”。
        for names in [
            &["후", "버즈", "겁쟁이"][..],
            &["봄날", "방탄소년단"],
            &["빅뱅", "거짓말"],
        ] {
            let parts: Vec<String> = names.iter().map(|s| garble(EUC_KR, s)).collect();
            let t = Tongue::of(parts.iter().map(String::as_str));
            assert_eq!(t.read(&parts[0]), names[0]);
        }
        let t = Tongue::of(["plain"]);
        assert_eq!(t.read("plain"), "plain");
        assert_eq!(Tongue::of(["plain"]), Tongue(None));
    }
}
