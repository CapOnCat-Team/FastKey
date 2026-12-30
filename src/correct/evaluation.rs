//! Fixed, repeatable comparison with the system dictionaries of this machine.
use super::*;
use crate::spell::{Com, Spelling};

#[test]
#[ignore = "evaluation depends on installed English and Russian spell providers"]
fn quality() {
    let _com = Com::start().unwrap();
    let db = Spelling::new();
    let samples=[
        (Ru, "здравствуйте добрый вечер пожалуйста спасибо большое завтра сегодня вечером встреча работа
        домой письмо сообщение сегодня утром ответ вопрос готово сейчас быстро правильно можно снова
        немного больше отличная погода хороший человек документ текст слово ошибка проверка исправить
        программа приложение компьютер телефон интернет клавиатура отправить получить написать скачать
        открыть посмотреть проверить сделать установить работает настройка память скорость русский
        английский язык автоматический исправление опечатка время будет очень потому который нужно
        завтра неделя месяц часто всегда никогда вместе почему когда сколько может точно конечно
        нравится помощь проблема решение важный первый второй последний пример проект задача новый файл
        место город номер машина книга музыка дорога минут спасибо адрес здоровье удобно отлично"),
        (En, "hello world please thanks morning evening tonight tomorrow yesterday friend family because
        another people something should could would never always sometimes often almost already before
        today meeting message email office computer system software program application download upload
        install update check document keyboard window language english russian correct mistake spelling
        error example school letter quick change different important possible necessary remember believe
        receive address answer question problem solution interesting successful experience beautiful
        tomorrow business number first second third last next going phone internet website contact home
        house afternoon night time project start finish wait send reply write read again available")
    ];
    let (mut n, mut hit, mut wrong, mut clean, mut fp) = (0, 0, 0, 0, 0);
    for (lang, words) in samples {
        assert!(db.supported(lang));
        for (i, word) in words.split_whitespace().enumerate() {
            let process = |s: &str| {
                propose(&db, &format!("{s} "), ' ', Options::default())
                    .map(|x| x.after.trim_end().to_owned())
            };
            clean += 1;
            if let Some(bad) = process(word) {
                println!("false: {word} -> {bad}");
                fp += 1;
            }
            let mut letters: Vec<char> = word.chars().collect();
            let j = 1 + (i * 19 + 3) % (letters.len() - 2);
            match i % 5 {
                0 => letters.swap(j, j + 1),
                1 => {
                    letters.remove(j);
                }
                2 => letters.insert(j, letters[j]),
                3 => {
                    letters[j] = if lang == Ru { 'р' } else { 't' };
                }
                _ => {
                    letters.swap(0, 1);
                    letters.insert(j + 1, letters[j]);
                }
            }
            let bad: String = letters.into_iter().collect();
            if bad == word || db.known(lang, &bad) == Some(true) {
                continue;
            }
            n += 1;
            match process(&bad) {
                Some(got) if got == word => hit += 1,
                Some(other) => {
                    wrong += 1;
                    println!("wrong: {bad} -> {other} (expected {word})");
                }
                None => println!("skip: {bad} -> {word}"),
            }
        }
    }
    for word in "FastKey Rust Windows GitHub GitLab кодекс Telegram WhatsApp Gmail Android Discord Firefox Chrome Яндекс Москва Администратор Python Linux OpenAI Microsoft WiFi WinAPI QRCode USB qwerty localhost example.com foo_bar test@example.org".split_whitespace() {
        clean+=1;
        if let Some(c)=propose(&db,&format!("{word} "),' ',Options::default()) {
            println!("false: {word} -> {}",c.after); fp+=1;
        }
    }
    println!(
        "errors={n} correct={hit} wrong={wrong} abstained={} controls={clean} false={fp}",
        n - hit - wrong
    );
}
#[test]
#[ignore = "Russian system dictionary benchmark"]
fn russian_keys() {
    let _com = Com::start().unwrap();
    let db = Spelling::new();
    assert!(db.supported(Ru));
    let words = "доброго старый звонок иногда компьютер работаю найти обычный отлично надеюсь можно вопрос посмотри сделаем делает говорить никогда назад нашего подумать дождь завтра квартира занятие школа города дороги вечером понял теперь счастье сколько ждать любимый слишком хорошо месяц немного другой правда сегодня обычно кажется только сейчас здесь каждый почти ничего совсем почему после лучше очень вместе осталось просто должны время этого будет спасибо приходите давайте правильно нужно пример интересный отличный конечно сначала давно письмо домой вчера завтра начало пожалуй небольшой русский текст сообщение человек встреча потому быстро всегда когда говорить привет работа важно ребёнок жизни дальше сейчас готова отлично бывает интернет написать кнопка клавиатура ошибка приложение исправление исправляет набора пропуск слово случайно второй буквы однажды нажал несколько проблема работает проверка номер скорость память";
    let mut false_positives = 0;
    for repeat in [false, true] {
        let (mut hit, mut wrong, mut total) = (0, 0, 0);
        let mut seen = std::collections::BTreeSet::new();
        for (i, w) in words.split_whitespace().enumerate() {
            if !seen.insert(w) {
                continue;
            }
            if !repeat && propose(&db, &format!("{w} "), ' ', Options::default()).is_some() {
                false_positives += 1;
            }
            let mut chars: Vec<_> = w.chars().collect();
            let pos = (i * 17 + 2) % chars.len();
            if repeat {
                chars.insert(pos, chars[pos])
            } else {
                chars.remove(pos);
            }
            let bad: String = chars.iter().collect();
            if db.known(Ru, &bad) == Some(true) {
                continue;
            }
            total += 1;
            if let Some(c) = propose(&db, &format!("{bad} "), ' ', Options::default()) {
                if c.after.trim() == w {
                    hit += 1;
                } else {
                    wrong += 1;
                    println!("wrong {bad} -> {} expected {w}", c.after);
                }
            } else {
                println!("skip {bad} -> {w}");
            }
        }
        println!(
            "repeat={repeat} total={total} correct={hit} wrong={wrong} controls={} false={false_positives}",
            seen.len()
        );
    }
}
#[test]
#[ignore = "Russian multi-error benchmark with Windows spelling"]
fn multiple_errors() {
    let _com = Com::start().unwrap();
    let db = Spelling::new();
    assert!(db.supported(Ru));
    let words="здравствуйте пожалуйста благодарю сообщение исправление предложение приложение клавиатура пользователь настройки полностью случайно необходимо программа работать проверка ошибка история интернет компьютер обновление почему сегодня хороший встреча вечером интересный рассказать написать проблема документ достаточно несколько посмотреть фотография начинается кажется значит приветствовать настоящий решение возможность родители учитель человек разговор праздник прекрасный путешествие замечательно действительно обязательно автомобиль последний вопрос ответить которые получать помощь неделя покупать примерно приятный поэтому раньше минута внимание магазин правильно конечно помнить товарищ готовить иногда однажды сказать просто".split_whitespace().collect::<Vec<_>>();
    for edits in [2, 3] {
        let (mut total, mut hit, mut wrong, mut controls) = (0, 0, 0, 0);
        for (i, &word) in words.iter().enumerate() {
            let mut a: Vec<char> = word.chars().collect();
            let n = a.len();
            if edits == 3 && n < 10 {
                continue;
            }
            if propose(&db, &format!("{word} "), ' ', Options::default()).is_some() {
                controls += 1;
            }
            let j = n - 2;
            match i % 4 {
                0 => {
                    a.insert(j, a[j]);
                    a.swap(0, 1);
                }
                1 => {
                    a.remove(j);
                    a.swap(1, 2);
                }
                2 => {
                    a.insert(j, a[j]);
                    a.remove(1);
                }
                _ => {
                    a.remove(j);
                    a.remove(1);
                }
            }
            if edits == 3 {
                let m = a.len() / 2;
                a.insert(m, a[m]);
            }
            let bad: String = a.into_iter().collect();
            if db.known(Ru, &bad) == Some(true) {
                continue;
            }
            total += 1;
            match propose(&db, &format!("{bad} "), ' ', Options::default()) {
                Some(c) if c.after.trim() == word => hit += 1,
                Some(c) => {
                    println!("wrong {bad} -> {} expected {word}", c.after);
                    wrong += 1;
                }
                None => println!("skip {bad} -> {word}"),
            }
        }
        println!(
            "edits={edits} total={total} correct={hit} wrong={wrong} changed_controls={controls}"
        );
    }
}
#[test]
#[ignore = "Russian contextual examples with Windows spelling"]
fn sentence_examples() {
    let _com = Com::start().unwrap();
    let db = Spelling::new();
    for (context, expected) in [
        ("Ребёнок погладил свою кшку ", "кошку"),
        ("Ребёнок съел свою кшку ", "кашку"),
        ("Он растопил старую пчку ", "печку"),
        ("Он открыл старую пчку ", "пачку"),
        ("Мы установили новое пиложеениие ", "приложение"),
        ("Я открыл новое пиложениие ", "приложение"),
        ("Сохранил все нсатройи ", "настройки"),
        ("Изменить текущие нсатройи ", "настройки"),
        ("Надо решить эту порблеа ", "проблему"),
        ("Мы решили эту прболму ", "проблему"),
        ("Я получил важное собщене ", "сообщение"),
        ("Я хочу вам рссказаь ", "рассказать"),
        ("Вчера я открыл большой докмуеннт ", "документ"),
    ] {
        let result =
            propose(&db, context, ' ', Options::default()).map(|c| c.after.trim().to_owned());
        println!("case {context} => {result:?} expected {expected}");
        assert_eq!(result.as_deref(), Some(expected), "{context}");
    }
}
