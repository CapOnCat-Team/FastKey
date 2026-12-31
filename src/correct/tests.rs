use super::*;

struct Stub {
    valid: &'static [&'static str],
    candidates: &'static [&'static str],
}
impl Dictionary for Stub {
    fn known(&self, _: Language, word: &str) -> Option<bool> {
        Some(self.valid.contains(&word))
    }
    fn suggestions(&self, _: Language, _: &str) -> Vec<String> {
        self.candidates.iter().map(|s| s.to_string()).collect()
    }
}
const DB: Stub = Stub {
    valid: &["люблю", "ошибка", "программа", "sample"],
    candidates: &[],
};

fn check(text: &str) -> Option<Change> {
    propose(&DB, text, text.chars().last()?, Options::default())
}

#[test]
fn layout_in_both_directions() {
    for (a, b, lang) in [
        ("ghbdtn ", "привет ", Ru),
        ("ghbtn ", "привет ", Ru),
        ("Ghbtn ", "Привет ", Ru),
        ("ghbtn, ", "привет, ", Ru),
        ("lf ", "да ", Ru),
        ("yt ", "не ", Ru),
        ("щл ", "ok ", En),
        ("Руддщ! ", "Hello! ", En),
        ("GHBDTN, ", "ПРИВЕТ, ", Ru),
        ("цщкдв ", "world ", En),
        ("ghjuhfvvf ", "программа ", Ru),
        ("k.,k. ", "люблю ", Ru),
        ("rfr? ", "как? ", Ru),
        ("gj;fkeqcnf ", "пожалуйста ", Ru),
    ] {
        assert_eq!(
            check(a),
            Some(Change {
                before: a.into(),
                after: b.into(),
                layout: Some(lang)
            }),
            "{a}"
        );
    }
}

#[test]
fn incomplete_wrong_layout_words_and_next_letters() {
    for (missed, expected) in [
        ("привт", "привет"),
        ("спасбо", "спасибо"),
        ("проврека", "проверка"),
        ("здраствуйте", "здравствуйте"),
        ("клавиатруа", "клавиатура"),
        ("mornng", "morning"),
        ("keybaord", "keyboard"),
    ] {
        let from = if missed.is_ascii() { En } else { Ru };
        let typed = transliterate(missed, from).unwrap();
        let result = check(&format!("{typed} ")).unwrap();
        assert_eq!(result.after, format!("{expected} "), "{typed}");
        assert_eq!(result.layout, Some(from));
    }
    assert_eq!(continuation("Rfr", Ru), "Как");
    assert_eq!(continuation("Руд", En), "Hel");
    assert_eq!(continuation("как", Ru), "как");
}

#[test]
fn preserves_case_delimiters_and_prefix() {
    for (before, after) in [
        ("Првиет! ", "Привет! "),
        ("teh ", "the "),
        ("расскладку ", "раскладку "),
        ("автомотически ", "автоматически "),
        ("Првиет!» ", "Привет!» "),
        ("Wrold. ", "World. "),
        ("СПАСБИО? ", "СПАСИБО? "),
        ("пожалуста, ", "пожалуйста, "),
        ("Првиет... ", "Привет... "),
        ("recieve: ", "receive: "),
        ("пирвет; ", "привет; "),
    ] {
        let c = check(&format!("Первая строка.\n«{before}")).unwrap();
        assert_eq!(
            c,
            Change {
                before: before.into(),
                after: after.into(),
                layout: None
            }
        );
    }
}

#[test]
fn no_edits_in_non_words() {
    for s in [
        "hello ",
        "DS ",
        "vs ",
        "go ",
        "he ",
        "LF ",
        "Привет ",
        "TeH ",
        "iWrold ",
        "ghbдtn ",
        "a_teh ",
        "test@wrold.",
        "https://wrold.",
        "C:\\wrold ",
        "#ghbdtn ",
        "1првиет ",
        "ghbdtn24 ",
        "abc-ghbdtn ",
        "wrold.org ",
        "те ",
        " ",
        "123 ",
        "💡ghbdtn ",
        "WROLD2 ",
        "отправить\n",
        "GHBDTN",
    ] {
        assert_eq!(check(s), None, "{s:?}");
    }
}

#[test]
fn requires_matching_separator_at_caret() {
    for end in ".,!?;:…\t\n".chars() {
        assert!(propose(&DB, &format!("ghbtn{end}"), end, Options::default()).is_none());
    }
    assert!(propose(&DB, "teh!", ' ', Options::default()).is_none());
    assert!(propose(&DB, "teh\n", '\n', Options::default()).is_none());
    assert!(propose(&DB, "wrold. next", ' ', Options::default()).is_none());
}

#[test]
fn known_words_have_priority() {
    let custom = Stub {
        valid: &["teh", "ghbdtn"],
        candidates: &[],
    };
    for s in ["teh ", "ghbdtn "] {
        assert!(propose(&custom, s, ' ', Options::default()).is_none());
    }
}

#[test]
fn ambiguous_suggestions_do_not_trigger() {
    let multiple = Stub {
        valid: &[],
        candidates: &["house", "mouse", "no use"],
    };
    assert!(propose(&multiple, "fouse ", ' ', Options::default()).is_none());
    let unique = Stub {
        valid: &[],
        candidates: &["computer", "computing", "computer"],
    };
    let fix = propose(&unique, "Computerr ", ' ', Options::default()).unwrap();
    assert_eq!(fix.after, "Computer ");
}

#[test]
fn independent_settings() {
    let mut opts = Options {
        switch: false,
        ..Options::default()
    };
    assert_eq!(propose(&DB, "ghbdtn ", ' ', opts).unwrap().layout, None);
    opts.layout = false;
    assert!(propose(&DB, "ghbdtn ", ' ', opts).is_none());
    assert!(propose(&DB, "teh ", ' ', opts).is_some());
    opts.spelling = false;
    assert!(propose(&DB, "teh ", ' ', opts).is_none());
}

#[test]
fn repairs_joined_words_mixed_letters_and_layout_typos() {
    for (before, after) in [
        ("Незнаю ", "Не знаю "),
        ("вобщем, ", "в общем, "),
        ("hеllo ", "hello "),
        ("привeт ", "привет "),
        ("ghdbtn ", "привет "),
        ("dont ", "don't "),
        ("Doesnt! ", "Doesn't! "),
    ] {
        assert_eq!(
            check(before).map(|c| c.after),
            Some(after.to_owned()),
            "{before:?}"
        );
    }
}

#[test]
fn embedded_model_without_a_system_dictionary() {
    struct Offline;
    impl Dictionary for Offline {
        fn known(&self, _: Language, _: &str) -> Option<bool> {
            None
        }
        fn suggestions(&self, _: Language, _: &str) -> Vec<String> {
            Vec::new()
        }
    }
    for (before, after) in [("письммо ", "письмо "), ("omrninng ", "morning ")] {
        assert_eq!(
            propose(&Offline, before, ' ', Options::default()).map(|x| x.after),
            Some(after.to_string())
        );
    }
}
#[test]
fn russian_repeated_letters_and_missing_letters_offline() {
    struct Offline;
    impl Dictionary for Offline {
        fn known(&self, _: Language, _: &str) -> Option<bool> {
            None
        }
        fn suggestions(&self, _: Language, _: &str) -> Vec<String> {
            Vec::new()
        }
    }
    let fix = |text: &str| {
        propose(&Offline, &format!("{text} "), ' ', Options::default())
            .map(|x| x.after.trim_end().to_owned())
    };
    for w in [
        "самообучение",
        "раскладка",
        "автозамена",
        "мессенджер",
        "клавиатура",
        "пользователями",
        "переключается",
        "автоматически",
    ] {
        assert_eq!(fix(w), None);
        for (i, c) in w.char_indices() {
            let mut doubled = w.to_owned();
            doubled.insert(i, c);
            assert_eq!(fix(&doubled).as_deref(), Some(w), "{doubled}");
        }
    }
    for (typed, correct) in [
        ("кнока", "кнопка"),
        ("прмер", "пример"),
        ("скрость", "скорость"),
        ("Прилжение", "Приложение"),
        ("автозмена", "автозамена"),
        ("переклчается", "переключается"),
    ] {
        assert_eq!(fix(typed).as_deref(), Some(correct), "{typed}");
    }
}
#[test]
fn everyday_russian_edits() {
    for (bad, good) in [
        ("ПРивет", "Привет"),
        ("Привеn", "Привет"),
        ("здравствуйтt", "здравствуйте"),
        ("мессенджре", "мессенджер"),
        ("переключнеие", "переключение"),
        ("ЗДравствуйте", "Здравствуйте"),
        ("впринципе", "в принципе"),
        ("неработает", "не работает"),
        ("уведолмения", "уведомления"),
    ] {
        assert_eq!(
            check(&format!("{bad} ")).map(|c| c.after),
            Some(format!("{good} ")),
            "{bad}"
        );
    }
    for word in [
        "FastKey",
        "ПРИВЕТ",
        "userID",
        "ABtest",
        "ПрИвет",
        "вчера",
        "сегодня",
        "мессенджере",
    ] {
        assert_eq!(check(&format!("{word} ")), None, "{word}");
    }
}
#[test]
fn multiple_russian_edits_without_windows() {
    for (typed, correct) in [
        ("Првиетт", "Привет"),
        ("Спсаиибо", "Спасибо"),
        ("Пожалуусста", "Пожалуйста"),
        ("Здравсттвууйтее", "Здравствуйте"),
        ("Клавиаттуураа", "Клавиатура"),
    ] {
        assert_eq!(
            check(&format!("{typed}! ")).map(|c| c.after),
            Some(format!("{correct}! ")),
            "{typed}"
        );
    }
    assert!(related("здравсттвууйтее", "здравствуйте"));
    assert!(!related("привет", "программа"));
}
#[test]
fn same_typo_different_sentence() {
    for (text, word) in [
        ("Сегодня я погладил свою кшку! ", "кошку! "),
        ("Сегодня я съел свою кшку! ", "кашку! "),
        ("С утра он растопил старую пчку ", "печку "),
        ("С утра он открыл старую пчку ", "пачку "),
        ("Я хочу вам рссказаь ", "рассказать "),
        ("Мы установили новое пиложеениие ", "приложение "),
    ] {
        assert_eq!(check(text).map(|c| c.after), Some(word.into()), "{text}");
    }
    for stop in [".", "!", "?", "…", "\n"] {
        assert_eq!(
            check(&format!("Я погладил{stop} Свою кшку ")),
            check("Свою кшку ")
        );
    }
    assert_eq!(
        check("Я погладил один два три четыре кшку "),
        check("один два три четыре кшку ")
    );
    assert_eq!(check("Я погладил свою кошку "), None);
    assert_eq!(check("Я съел свою user@кшку "), None);
}

#[test]
fn technology_and_layout() {
    for (a, b) in [
        ("клавеатура", "клавиатура"),
        ("клавиатруа", "клавиатура"),
        ("поттому", "потому"),
        ("клавитра", "клавиатура"),
        ("Клаввиатруа", "Клавиатура"),
        ("клаввиаттуура", "клавиатура"),
        ("клавитуру", "клавиатуру"),
        ("скриншто", "скриншот"),
        ("месенжер", "мессенджер"),
        ("аккаутн", "аккаунт"),
        ("фремворк", "фреймворк"),
        ("репозторй", "репозиторий"),
        ("rkfdbfnehf", "клавиатура"),
        ("rkfdtfnehf", "клавиатура"),
    ] {
        let change = check(&format!("{a} "));
        assert_eq!(change.as_ref().map(|x| x.after.trim()), Some(b), "{a}");
        if a.is_ascii() {
            assert_eq!(change.unwrap().layout, Some(Ru));
        }
    }
    for w in [
        "клавиатура",
        "клавиатурой",
        "клавиатур",
        "скриншоты",
        "keyboard",
        "программист",
        "дедлайн",
    ] {
        assert!(check(&format!("{w} ")).is_none(), "{w}");
    }
}
