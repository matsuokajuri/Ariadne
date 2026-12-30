//! 样本由 Python 的 pickle 写出；PyTorch 和 pandas 的类是照名字仿造的。

use base64::Engine as _;
use specular_core::Source;
use std::sync::Arc;

fn held(name: &str, b64: &str) -> Arc<Source> {
    let b = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap();
    Arc::new(Source::from_vec(name, b))
}

/// 各张表的名字和里面的内容，一行一行，格子之间一条竖线。
fn sheets(source: &Arc<Source>) -> (Vec<(String, Vec<String>)>, Vec<String>) {
    let (_, all, told) = super::open(source, "表".into()).unwrap().unwrap();
    let all = all.into_iter().map(|(name, r)| {
        let n = r.heads().len();
        let rows = r.read(0, 1000, 0..n, false);
        let mut out = vec![r.heads().join("|")];
        for row in rows {
            let row: Vec<String> = row.into_iter().map(|d| d.text).collect();
            out.push(row.join("|"));
        }
        (name, out)
    });
    (all.collect(), told)
}

#[test]
fn a_model_of_pytorch() {
    for (name, b64) in [("net.pt", NET), ("old.pth", OLD)] {
        let source = held(name, b64);
        let (all, told) = sheets(&source);
        assert!(told.is_empty(), "{told:?}");
        assert_eq!(all.len(), 2, "{all:?}");
        let list = &all[0].1;
        assert!(
            list[1].starts_with("model.conv1.weight|float32|64 × 3 × 7 × 7|9408|"),
            "{list:?}"
        );
        assert!(
            list[2].starts_with("model.fc.bias|float32|1000|1000|"),
            "{list:?}"
        );
        assert!(list[3].starts_with("model.step|int64||1|"), "{list:?}");
        assert_eq!(
            all[1].1[1..],
            ["epoch|int|12", "lr|float|0.001", "note|str|第一轮"]
        );
        assert!(crate::open(source).is_ok());
    }
}

#[test]
fn things_of_python() {
    for (name, b64) in [("a.pkl", THINGS_2), ("b.pickle", THINGS_4)] {
        let (all, _) = sheets(&held(name, b64));
        let list = &all.last().unwrap().1;
        for want in [
            "当天|datetime.date|2026-12-30",
            "时刻|datetime.datetime|2026-12-30 09:05:07.250000",
            "宠物|zoo.animals.Dog|",
            "宠物.name|str|旺财",
            "宠物.food|list|[骨头, 肉]",
            "宠物.size|ndarray[int32]|(2 × 3) 0, 1, 2, 3, 4, 5",
            "长数|int|0x400000000000000000",
            "负数|int|-300",
            "集合|set|{1}",
            "空|None|None",
            "真|bool|true",
            "嵌套[1].a|int|2",
            "平均|numpy.core.multiarray.scalar|0.1",
            "时间|ndarray[datetime64[s]]|2026-01-02, 2026-01-03 04:05:06",
            "布尔|ndarray[bool]|true, false",
            "名字|ndarray[str]|春, 秋天",
        ] {
            let want = want.to_owned();
            let near = want.split('|').next().unwrap();
            let own = list.iter().find(|l| l.split('|').next() == Some(near));
            let same = own.map(|l| l.replace("numpy._core.", "numpy.core."));
            assert_eq!(same, Some(want));
        }
        // 自己套着自己的只列一次。
        assert!(list.iter().any(|l| l.starts_with("自己|dict|")));
        assert!(
            all[0].1[1].starts_with("大数组|float64|12 × 4|48|"),
            "{all:?}"
        );
    }
}

#[test]
fn tables_of_pandas() {
    let (all, told) = sheets(&held("a.pkl", FRAME));
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].0, "表");
    assert_eq!(
        all[0].1,
        [
            "|品名|单价|数量|金额|日期|等级|库存",
            "0|梨|1.5|3|10.0|2026-12-30|乙|7",
            "1|苹果|2.25|-4|20.0|2026-12-31 08:30:00|甲|NULL",
            "2|柿子|NaN|5|30.0|NULL|NULL|9",
        ]
    );
    let (all, _) = sheets(&held("b.pkl", SEVERAL));
    let names: Vec<&str> = all.iter().map(|a| &*a.0).collect();
    assert_eq!(names, ["气温", "旧", ariadne_lang::t!("其他内容")]);
    assert_eq!(
        all[0].1,
        ["|气温", "一月 / 1|1.5", "一月 / 2|2.5", "二月 / 1|3.5"]
    );
    assert_eq!(all[1].1, ["|a|b", "x|1|3", "y|2|4"]);
}

#[test]
fn broken_ones_are_refused() {
    let whole = base64::engine::general_purpose::STANDARD
        .decode(FRAME)
        .unwrap();
    for cut in [3, 40, whole.len() / 2, whole.len() - 1] {
        let source = Arc::new(Source::from_vec("a.pkl", whole[..cut].to_vec()));
        assert!(super::open(&source, String::new()).is_none_or(|m| m.is_err()));
    }
    // 改坏一个字节也不会停在那儿。
    for i in 0..whole.len() {
        let mut b = whole.clone();
        b[i] ^= 0x15;
        let _ = super::open(&Arc::new(Source::from_vec("a.pkl", b)), String::new());
    }
}

const NET: &str = "\
UEsDBBQAAAAAALxMnl3g7kWMxAEAAMQBAAAMAAAAbmV0L2RhdGEucGtsgAJ9cQAoWAUAAABlcG9jaHEBSwxYAgAAAGxycQJH\
P1BiTdLxqfxYBQAAAG1vZGVscQNjY29sbGVjdGlvbnMKT3JkZXJlZERpY3QKcQQpUnEFKFgMAAAAY29udjEud2VpZ2h0cQZj\
dG9yY2guX3V0aWxzCl9yZWJ1aWxkX3RlbnNvcl92MgpxBygoWAcAAABzdG9yYWdlcQhjdG9yY2gKRmxvYXRTdG9yYWdlCnEJ\
WAEAAAAwcQpYAwAAAGNwdXELTcAkdHEMUUsAKEtASwNLB0sHdHENKEuTSzFLB0sBdHEOiWgEKVJxD3RxEFJxEVgHAAAAZmMu\
Ymlhc3ESY3RvcmNoLl91dGlscwpfcmVidWlsZF9wYXJhbWV0ZXIKcRNoBygoaAhoCVgBAAAAMXEUaAtN6AN0cRVRSwBN6AOF\
cRZLAYVxF4loBClScRh0cRlScRqIaAQpUnEbh3EcUnEdWAQAAABzdGVwcR5oBygoaAhjdG9yY2gKTG9uZ1N0b3JhZ2UKcR9Y\
AQAAADJxIGgLSwF0cSFRSwApKYloBClScSJ0cSNScSR1WAQAAABub3RlcSVYCQAAAOesrOS4gOi9rnEmdS5QSwMEFAAAAAAA\
vEyeXdGeZ1UCAAAAAgAAAAsAAABuZXQvdmVyc2lvbjMKUEsDBBQAAAAAALxMnl1VS7vsEAAAABAAAAAKAAAAbmV0L2RhdGEv\
MAAAAAAAAAAAAAAAAAAAAABQSwECFAAUAAAAAAC8TJ5d4O5FjMQBAADEAQAADAAAAAAAAAAAAAAAgAEAAAAAbmV0L2RhdGEu\
cGtsUEsBAhQAFAAAAAAAvEyeXdGeZ1UCAAAAAgAAAAsAAAAAAAAAAAAAAIAB7gEAAG5ldC92ZXJzaW9uUEsBAhQAFAAAAAAA\
vEyeXVVLu+wQAAAAEAAAAAoAAAAAAAAAAAAAAIABGQIAAG5ldC9kYXRhLzBQSwUGAAAAAAMAAwCrAAAAUQIAAAAA";

const OLD: &str = "\
gAKKCmz8nEb5IGqoUBkugAJN6QMugAJ9cQBYDQAAAGxpdHRsZV9lbmRpYW5xAYhzLoACfXEAKFgFAAAAZXBvY2hxAUsMWAIA\
AABscnECRz9QYk3S8an8WAUAAABtb2RlbHEDY2NvbGxlY3Rpb25zCk9yZGVyZWREaWN0CnEEKVJxBShYDAAAAGNvbnYxLndl\
aWdodHEGY3RvcmNoLl91dGlscwpfcmVidWlsZF90ZW5zb3JfdjIKcQcoKFgHAAAAc3RvcmFnZXEIY3RvcmNoCkZsb2F0U3Rv\
cmFnZQpxCVgBAAAAMHEKWAMAAABjcHVxC03AJHRxDFFLAChLQEsDSwdLB3RxDShLk0sxSwdLAXRxDoloBClScQ90cRBScRFY\
BwAAAGZjLmJpYXNxEmN0b3JjaC5fdXRpbHMKX3JlYnVpbGRfcGFyYW1ldGVyCnETaAcoKGgIaAlYAQAAADFxFGgLTegDdHEV\
UUsATegDhXEWSwGFcReJaAQpUnEYdHEZUnEaiGgEKVJxG4dxHFJxHVgEAAAAc3RlcHEeaAcoKGgIY3RvcmNoCkxvbmdTdG9y\
YWdlCnEfWAEAAAAycSBoC0sBdHEhUUsAKSmJaAQpUnEidHEjUnEkdVgEAAAAbm90ZXElWAkAAADnrKzkuIDova5xJnUugAJd\
cQBYAQAAADBxAWEu";

const THINGS_2: &str = "\
gAJ9cQAoWAYAAADlvZPlpKlxAWNkYXRldGltZQpkYXRlCnECY19jb2RlY3MKZW5jb2RlCnEDWAUAAAAHw6oMHnEEWAYAAABs\
YXRpbjFxBYZxBlJxB4VxCFJxCVgGAAAA5pe25Yi7cQpjZGF0ZXRpbWUKZGF0ZXRpbWUKcQtoA1gNAAAAB8OqDB4JBQcDw5DC\
kHEMaAWGcQ1ScQ6FcQ9ScRBYBgAAAOWuoOeJqXERY3pvby5hbmltYWxzCkRvZwpxEimBcRN9cRQoWAQAAABuYW1lcRVYBgAA\
AOaXuui0onEWWAMAAABhZ2VxF0sDWAQAAABmb29kcRhdcRkoWAYAAADpqqjlpLRxGlgDAAAA6IKJcRtlWAQAAABzaXplcRxj\
bnVtcHkuX2NvcmUubXVsdGlhcnJheQpfcmVjb25zdHJ1Y3QKcR1jbnVtcHkKbmRhcnJheQpxHksAhXEfaANYAQAAAGJxIGgF\
hnEhUnEih3EjUnEkKEsBSwJLA4ZxJWNudW1weQpkdHlwZQpxJlgCAAAAaTRxJ4mIh3EoUnEpKEsDWAEAAAA8cSpOTk5K////\
/0r/////SwB0cStiiWgDWBgAAAAAAAAAAQAAAAIAAAADAAAABAAAAAUAAABxLGgFhnEtUnEudHEvYnViWAYAAADplb/mlbBx\
MIoJAAAAAAAAAABAWAYAAADotJ/mlbBxMUrU/v//WAYAAADmta7ngrlxMkc/+AAAAAAAAFgGAAAA5a2X6IqCcTNoA1gDAAAA\
AAECcTRoBYZxNVJxNlgGAAAA6ZuG5ZCIcTdjX19idWlsdGluX18Kc2V0CnE4XXE5SwFhhXE6UnE7WAMAAADnqbpxPE5YAwAA\
AOecn3E9iFgGAAAA5bWM5aWXcT5dcT8ofXFAWAEAAABhcUFLAXN9cUJoQUsCc2VYBgAAAOW5s+Wdh3FDY251bXB5Ll9jb3Jl\
Lm11bHRpYXJyYXkKc2NhbGFyCnFEaCZYAgAAAGY0cUWJiIdxRlJxRyhLA2gqTk5OSv////9K/////0sAdHFIYmgDWAcAAADD\
jcOMw4w9cUloBYZxSlJxS4ZxTFJxTVgJAAAA5aSn5pWw57uEcU5oHWgeSwCFcU9oIodxUFJxUShLAUsMSwSGcVJoJlgCAAAA\
ZjhxU4mIh3FUUnFVKEsDWAEAAAA+cVZOTk5K/////0r/////SwB0cVdiiWgDWIABAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AABxWGgFhnFZUnFadHFbYlgGAAAA5pe26Ze0cVxoHWgeSwCFcV1oIodxXlJxXyhLAUsChXFgaCZYAgAAAE04cWGJiIdxYlJx\
YyhLBGgqTk5OSv////9K/////0sATihoA1gBAAAAc3FkaAWGcWVScWZLAUsBSwF0cWeGcWh0cWliiWgDWBIAAADCgApXaQAA\
AABywpVYaQAAAABxamgFhnFrUnFsdHFtYlgGAAAA5biD5bCUcW5oHWgeSwCFcW9oIodxcFJxcShLAUsChXFyaCZYAgAAAGIx\
cXOJiIdxdFJxdShLA1gBAAAAfHF2Tk5OSv////9K/////0sAdHF3YoloA1gCAAAAAQBxeGgFhnF5UnF6dHF7YlgGAAAA5ZCN\
5a2XcXxoHWgeSwCFcX1oIodxflJxfyhLAUsChXGAaCZYAgAAAFUycYGJiIdxglJxgyhLA2gqTk5OSwhLBEsIdHGEYoloA1gR\
AAAAJWYAAAAAAADDi3kAAClZAABxhWgFhnGGUnGHdHGIYlgGAAAA6Ieq5bexcYloAHUu";

const THINGS_4: &str = "\
gASVAQUAAAAAAAB9lCiMBuW9k+WkqZSMCGRhdGV0aW1llIwEZGF0ZZSTlEMEB+oMHpSFlFKUjAbml7bliLuUaAKMCGRhdGV0\
aW1llJOUQwoH6gweCQUHA9CQlIWUUpSMBuWuoOeJqZSMC3pvby5hbmltYWxzlIwDRG9nlJOUKYGUfZQojARuYW1llIwG5pe6\
6LSilIwDYWdllEsDjARmb29klF2UKIwG6aqo5aS0lIwD6IKJlGWMBHNpemWUjBZudW1weS5fY29yZS5tdWx0aWFycmF5lIwM\
X3JlY29uc3RydWN0lJOUjAVudW1weZSMB25kYXJyYXmUk5RLAIWUQwFilIeUUpQoSwFLAksDhpRoH4wFZHR5cGWUk5SMAmk0\
lImIh5RSlChLA4wBPJROTk5K/////0r/////SwB0lGKJQxgAAAAAAQAAAAIAAAADAAAABAAAAAUAAACUdJRidWKMBumVv+aV\
sJSKCQAAAAAAAAAAQIwG6LSf5pWwlErU/v//jAbmta7ngrmURz/4AAAAAAAAjAblrZfoioKUQwMAAQKUjAbpm4blkIiUj5Qo\
SwGQjAPnqbqUTowD55yflIiMBuW1jOWll5RdlCh9lIwBYZRLAXN9lGg8SwJzZYwG5bmz5Z2HlGgcjAZzY2FsYXKUk5RoKIwC\
ZjSUiYiHlFKUKEsDaCxOTk5K/////0r/////SwB0lGJDBM3MzD2UhpRSlIwJ5aSn5pWw57uElGgeaCFLAIWUaCOHlFKUKEsB\
SwxLBIaUaCiMAmY4lImIh5RSlChLA4wBPpROTk5K/////0r/////SwB0lGKJQoABAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\
AACUdJRijAbml7bpl7SUaB5oIUsAhZRoI4eUUpQoSwFLAoWUaCiMAk04lImIh5RSlChLBGgsTk5OSv////9K/////0sATihD\
AXOUSwFLAUsBdJSGlHSUYolDEIAKV2kAAAAAcpVYaQAAAACUdJRijAbluIPlsJSUaB5oIUsAhZRoI4eUUpQoSwFLAoWUaCiM\
AmIxlImIh5RSlChLA4wBfJROTk5K/////0r/////SwB0lGKJQwIBAJR0lGKMBuWQjeWtl5RoHmghSwCFlGgjh5RSlChLAUsC\
hZRoKIwCVTKUiYiHlFKUKEsDaCxOTk5LCEsESwh0lGKJQxAlZgAAAAAAAMt5AAApWQAAlHSUYowG6Ieq5bexlGgAdS4=";

const FRAME: &str = "\
gAWV+wYAAAAAAACMEXBhbmRhcy5jb3JlLmZyYW1llIwJRGF0YUZyYW1llJOUKYGUfZQojARfbWdylIwecGFuZGFzLmNvcmUu\
aW50ZXJuYWxzLm1hbmFnZXJzlIwMQmxvY2tNYW5hZ2VylJOUKIwWcGFuZGFzLl9saWJzLmludGVybmFsc5SMD191bnBpY2ts\
ZV9ibG9ja5STlIwWbnVtcHkuX2NvcmUubXVsdGlhcnJheZSMDF9yZWNvbnN0cnVjdJSTlIwFbnVtcHmUjAduZGFycmF5lJOU\
SwCFlEMBYpSHlFKUKEsBSwFLA4aUaA+MBWR0eXBllJOUjAJPOJSJiIeUUpQoSwOMAXyUTk5OSv////9K/////0s/dJRiiV2U\
KIwD5qKolIwG6Iu55p6clIwG5p+/5a2QlGV0lGKMCGJ1aWx0aW5zlIwFc2xpY2WUk5RLAEsBSwGHlFKUSwKHlFKUaAuME251\
bXB5Ll9jb3JlLm51bWVyaWOUjAtfZnJvbWJ1ZmZlcpSTlCiWMAAAAAAAAAAAAAAAAAD4PwAAAAAAACRAAAAAAAAAAkAAAAAA\
AAA0QAAAAAAAAPh/AAAAAAAAPkCUaBiMAmY4lImIh5RSlChLA4wBPJROTk5K/////0r/////SwB0lGJLAksDhpSMAUaUdJRS\
lGgsKJYQAAAAAAAAAAEAAAAAAAAAAwAAAAAAAACUaBiMAmk4lImIh5RSlChLA2gxTk5OSv////9K/////0sAdJRiSwKFlIwB\
Q5R0lFKUSwKHlFKUaAtoLCiWGAAAAAAAAAADAAAAAAAAAPz/////////BQAAAAAAAACUaDpLAUsDhpRoPXSUUpRoJUsCSwNL\
AYeUUpRLAoeUUpRoC4wTcGFuZGFzLl9saWJzLmFycmF5c5SMHF9fcHl4X3VucGlja2xlX05EQXJyYXlCYWNrZWSUk5SMHHBh\
bmRhcy5jb3JlLmFycmF5cy5kYXRldGltZXOUjA1EYXRldGltZUFycmF5lJOUSpA5MgdOh5RSlGgOaBFLAIWUaBOHlFKUKEsB\
SwFLA4aUaBiMAk04lImIh5RSlChLBGgxTk5OSv////9K/////0sATihDAm5zlEsBSwFLAXSUhpR0lGKJQxgAAP/4+971GABQ\
byhlSfYYAAAAAAAAAICUdJRiaBiMAk04lImIh5RSlChLBGgxTk5OSv////9K/////0sATihDAm5zlEsBSwFLAXSUhpR0lGJ9\
lIeUYmglSwRLBUsBh5RSlEsCh5RSlGgLaEyMHnBhbmRhcy5jb3JlLmFycmF5cy5jYXRlZ29yaWNhbJSMC0NhdGVnb3JpY2Fs\
lJOUSpA5MgdOh5RSlGgsKJYDAAAAAAAAAAEA/5RoGIwCaTGUiYiHlFKUKEsDaBxOTk5K/////0r/////SwB0lGJLA4WUaD10\
lFKUjBlwYW5kYXMuY29yZS5kdHlwZXMuZHR5cGVzlIwQQ2F0ZWdvcmljYWxEdHlwZZSTlCmBlH2UKIwKY2F0ZWdvcmllc5SM\
GHBhbmRhcy5jb3JlLmluZGV4ZXMuYmFzZZSMCl9uZXdfSW5kZXiUk5Rof4wFSW5kZXiUk5R9lCiMBGRhdGGUaA5oEUsAhZRo\
E4eUUpQoSwFLAoWUaBuJXZQojAPnlLKUjAPkuZmUZXSUYowEbmFtZZROdYaUUpSMB29yZGVyZWSUiXVifZSHlGJoJUsFSwZL\
AYeUUpRLAoeUUpRoC4wacGFuZGFzLmNvcmUuYXJyYXlzLmludGVnZXKUjAxJbnRlZ2VyQXJyYXmUk5QpgZR9lCiMBV9kYXRh\
lGgsKJYYAAAAAAAAAAcAAAAAAAAACAAAAAAAAAAJAAAAAAAAAJRoOksDhZRoPXSUUpSMBV9tYXNrlGgsKJYDAAAAAAAAAAAB\
AJRoGIwCYjGUiYiHlFKUKEsDaBxOTk5K/////0r/////SwB0lGJLA4WUaD10lFKUdWJoJUsGSwdLAYeUUpRLAoeUUpR0lF2U\
KGiBaIN9lChohWgOaBFLAIWUaBOHlFKUKEsBSweFlGgbiV2UKIwG5ZOB5ZCNlIwG5Y2V5Lu3lIwG5pWw6YePlIwG6YeR6aKd\
lIwG5pel5pyflIwG562J57qnlIwG5bqT5a2YlGV0lGJojk51hpRSlGiBjBlwYW5kYXMuY29yZS5pbmRleGVzLnJhbmdllIwK\
UmFuZ2VJbmRleJSTlH2UKGiOTowFc3RhcnSUSwCMBHN0b3CUSwOMBHN0ZXCUSwF1hpRSlGWGlFKUjARfdHlwlIwJZGF0YWZy\
YW1llIwJX21ldGFkYXRhlF2UjAVhdHRyc5R9lIwGX2ZsYWdzlH2UjBdhbGxvd3NfZHVwbGljYXRlX2xhYmVsc5SIc3ViLg==";

const SEVERAL: &str = "\
gAJ9cQAoWAYAAADmsJTmuKlxAWNwYW5kYXMuY29yZS5zZXJpZXMKU2VyaWVzCnECKYFxA31xBChYBAAAAF9tZ3JxBWNwYW5k\
YXMuY29yZS5pbnRlcm5hbHMubWFuYWdlcnMKU2luZ2xlQmxvY2tNYW5hZ2VyCnEGY3BhbmRhcy5fbGlicy5pbnRlcm5hbHMK\
X3VucGlja2xlX2Jsb2NrCnEHY251bXB5Ll9jb3JlLm11bHRpYXJyYXkKX3JlY29uc3RydWN0CnEIY251bXB5Cm5kYXJyYXkK\
cQlLAIVxCmNfY29kZWNzCmVuY29kZQpxC1gBAAAAYnEMWAYAAABsYXRpbjFxDYZxDlJxD4dxEFJxEShLAUsDhXESY251bXB5\
CmR0eXBlCnETWAIAAABmOHEUiYiHcRVScRYoSwNYAQAAADxxF05OTkr/////Sv////9LAHRxGGKJaAtYGQAAAAAAAAAAAMO4\
PwAAAAAAAARAAAAAAAAADEBxGWgNhnEaUnEbdHEcYmNfX2J1aWx0aW5fXwpzbGljZQpxHUsASwNLAYdxHlJxH0sBh3EgUnEh\
Y3BhbmRhcy5jb3JlLmluZGV4ZXMuYmFzZQpfbmV3X0luZGV4CnEiY3BhbmRhcy5jb3JlLmluZGV4ZXMubXVsdGkKTXVsdGlJ\
bmRleApxI31xJChYBgAAAGxldmVsc3ElXXEmKGgiY3BhbmRhcy5jb3JlLmluZGV4ZXMuYmFzZQpJbmRleApxJ31xKChYBAAA\
AGRhdGFxKWgIaAlLAIVxKmgPh3ErUnEsKEsBSwKFcS1oE1gCAAAATzhxLomIh3EvUnEwKEsDWAEAAAB8cTFOTk5K/////0r/\
////Sz90cTJiiV1xMyhYBgAAAOS4gOaciHE0WAYAAADkuozmnIhxNWV0cTZiWAQAAABuYW1lcTdOdYZxOFJxOWgiaCd9cToo\
aCloCGgJSwCFcTtoD4dxPFJxPShLAUsChXE+aBNYAgAAAGk4cT+JiIdxQFJxQShLA2gXTk5OSv////9K/////0sAdHFCYolo\
C1gQAAAAAQAAAAAAAAACAAAAAAAAAHFDaA2GcURScUV0cUZiaDdOdYZxR1JxSGVYBQAAAGNvZGVzcUldcUooaAhoCUsAhXFL\
aA+HcUxScU0oSwFLA4VxTmgTWAIAAABpMXFPiYiHcVBScVEoSwNoMU5OTkr/////Sv////9LAHRxUmKJaAtYAwAAAAAAAXFT\
aA2GcVRScVV0cVZiaAhoCUsAhXFXaA+HcVhScVkoSwFLA4VxWmhRiWgLWAMAAAAAAQBxW2gNhnFcUnFddHFeYmVYCQAAAHNv\
cnRvcmRlcnFfTlgFAAAAbmFtZXNxYF1xYShOTmV1hnFiUnFjhnFkUnFlWAQAAABfdHlwcWZYBgAAAHNlcmllc3FnWAkAAABf\
bWV0YWRhdGFxaF1xaVgFAAAAX25hbWVxamFYBQAAAGF0dHJzcWt9cWxYBgAAAF9mbGFnc3FtfXFuaGpoAXViWAMAAADml6dx\
b2NwYW5kYXMuY29yZS5mcmFtZQpEYXRhRnJhbWUKcXApgXFxfXFyKGgFY3BhbmRhcy5jb3JlLmludGVybmFscy5vbGQKQmxv\
Y2tNYW5hZ2VyCnFzKYFxdChdcXUoaCJoJ31xdihoKWgIaAlLAIVxd2gPh3F4UnF5KEsBSwKFcXpoMIldcXsoWAEAAABhcXxo\
DGV0cX1iaDdOdYZxflJxf2giaCd9cYAoaCloCGgJSwCFcYFoD4dxglJxgyhLAUsChXGEaDCJXXGFKFgBAAAAeHGGWAEAAAB5\
cYdldHGIYmg3TnWGcYlScYplXXGLaAhoCUsAhXGMaA+HcY1ScY4oSwFLAksChnGPaEGJaAtYIAAAAAEAAAAAAAAAAgAAAAAA\
AAADAAAAAAAAAAQAAAAAAAAAcZBoDYZxkVJxknRxk2JhXXGUfXGVWAYAAAAwLjE0LjFxln1xlyhYBAAAAGF4ZXNxmGh1WAYA\
AABibG9ja3NxmV1xmn1xmyhYBgAAAHZhbHVlc3GcaI5YCAAAAG1ncl9sb2NzcZ1oHUsASwJLAYdxnlJxn3VhdXN0caBiaGZY\
CQAAAGRhdGFmcmFtZXGhaGhdcaJoa31xo2htfXGkWBcAAABhbGxvd3NfZHVwbGljYXRlX2xhYmVsc3GliHN1YlgGAAAA6K+0\
5piOcaZYBgAAAOa1i+ermXGndS4=";
