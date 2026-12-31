mod model;
use model::Model;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Ru,
    En,
}

use Language::*;

impl Language {
    pub fn opposite(self) -> Language {
        match self {
            Ru => En,
            En => Ru,
        }
    }

    fn accepts(self, c: char) -> bool {
        match self {
            Ru => matches!(c, 'а'..='я' | 'ё'),
            En => c.is_ascii_lowercase(),
        }
    }
}

pub trait Dictionary {
    // None means the provider cannot check this word.
    fn known(&self, language: Language, word: &str) -> Option<bool>;
    fn suggestions(&self, language: Language, word: &str) -> Vec<String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub before: String,
    pub after: String,
    pub layout: Option<Language>,
}

#[derive(Clone, Copy)]
pub struct Options {
    pub wave: bool,
    pub spelling: bool,
    pub layout: bool,
    pub switch: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            wave: true,
            spelling: true,
            layout: true,
            switch: true,
        }
    }
}

pub const MAX_WORD: usize = 32;
pub const CONTEXT: i32 = 48;
pub const DELIMITERS: &str = " .,!?;:…)»”\"";

fn transliterate(word: &str, from: Language) -> Option<String> {
    const US: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
    const RU: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";
    let (a, b) = if from == En { (US, RU) } else { (RU, US) };
    word.chars()
        .map(|c| {
            let i = a.chars().position(|k| c == k)?;
            b.chars().nth(i)
        })
        .collect()
}

// The spelling overrides are intentionally narrow. Keep real words out of this list.
fn common_typo(s: &str) -> Option<&'static str> {
    Some(match s {
        "сегдня" | "сиводня" => "сегодня",
        "попробывать" => "попробовать",
        "попробывал" => "попробовал",
        "помоему" => "по-моему",
        "впринципе" => "в принципе",
        "всмысле" => "в смысле",
        "попричине" => "по причине",
        "кстате" => "кстати",
        "вообщето" | "вообшето" => "вообще-то",
        "навреное" | "наверноя" => "наверное",
        "обязательнось" => "обязательность",
        "будетли" => "будет ли",
        "можноли" => "можно ли",
        "неполучается" => "не получается",
        "неработает" => "не работает",
        "неполучилось" => "не получилось",
        "нехочу" => "не хочу",
        "непонимаю" => "не понимаю",
        "немножка" => "немножко",
        "врядли" => "вряд ли",
        "вобщем" | "вообщем" => "в общем",
        "незнаю" => "не знаю",
        "немогу" => "не могу",
        "небуду" => "не буду",
        "потомучто" | "патамушта" => "потому что",
        "какбудто" => "как будто",
        "попрежнему" => "по-прежнему",
        "всётаки" | "всетаки" => "всё-таки",
        "ктото" => "кто-то",
        "чтото" => "что-то",
        "както" => "как-то",
        "почемуто" => "почему-то",
        "изза" => "из-за",
        "зделать" => "сделать",
        "здесьь" | "зделсь" | "сдесь" => "здесь",
        "извените" => "извините",
        "позжалуйста" | "пожайлуйста" => "пожалуйста",
        "будующий" => "будущий",
        "сдесьже" => "здесь же",
        "чуствовать" => "чувствовать",
        "учавствовать" => "участвовать",
        "прийдёт" => "придёт",
        "придти" => "прийти",
        "следущий" => "следующий",
        "вообше" | "ваобще" => "вообще",
        "алгоритим" => "алгоритм",
        "клавиатруа" => "клавиатура",
        "тестт" | "тсет" => "тест",
        "alot" => "a lot",
        "dont" => "don't",
        "doesnt" => "doesn't",
        "didnt" => "didn't",
        "isnt" => "isn't",
        "wasnt" => "wasn't",
        "couldnt" => "couldn't",
        "wouldnt" => "wouldn't",
        "shouldnt" => "shouldn't",
        "youre" => "you're",
        "theyre" => "they're",
        "immediatly" => "immediately",
        "neccessary" | "necesary" => "necessary",
        "occurence" => "occurrence",
        "succesful" | "successfull" => "successful",
        "writting" => "writing",
        "acheive" => "achieve",
        "tset" | "tets" => "test",
        "првиет" | "привте" | "приет" | "превет" | "приветт" | "пирвет" | "привеет" | "привт"
        | "првет" | "приве" | "привитт" => "привет",
        "спсаибо" | "спасбио" | "спсибо" | "спосибо" | "спаисбо" | "спасибоо" => {
            "спасибо"
        }
        "пожалуйтса" | "пожалуста" | "пожалустаа" | "пожайлуста" | "пожалста" => {
            "пожалуйста"
        }
        "здраствуйте" | "здравстуйте" | "здравсвуйте" => {
            "здравствуйте"
        }
        "сегодян" | "сегоня" | "севодня" => "сегодня",
        "сечас" | "сейчса" | "сейас" => "сейчас",
        "хоршо" | "харошо" | "хорошшо" => "хорошо",
        "какаой" | "какойй" => "какой",
        "кокда" | "когад" => "когда",
        "потмоу" => "потому",
        "можетт" => "может",
        "расскладка" | "раскалдка" | "раскладкка" | "раскладкаа" => {
            "раскладка"
        }
        "расскладку" | "раскалдку" | "раскладкку" => "раскладку",
        "расскладки" | "раскалдки" => "раскладки",
        "автомотически" | "автоматичеки" | "автоматиески" | "автоматическ" => {
            "автоматически"
        }
        "испавление" | "исправлене" | "иправление" | "исправленние" => {
            "исправление"
        }
        "исправелния" | "иправления" | "испрвления" => "исправления",
        "ошбика" | "ашибка" | "ошибкка" => "ошибка",
        "ошбики" | "ашибки" | "ошикби" => "ошибки",
        "приветсвую" | "преветствую" => "приветствую",
        "пажалуйста" | "пожалуйсто" => "пожалуйста",
        "привееет" | "привеи" | "пивет" | "привкт" | "привнт" | "приведт" => {
            "привет"
        }
        "спасиб" | "спасиибо" | "спасибоа" | "спасибоь" => "спасибо",
        "делаа" | "длеа" | "деал" => "дела",
        "кка" | "каак" | "какк" => "как",
        "сейчяс" => "сейчас",
        "чесно" => "честно",
        "обезательно" | "обязательноо" => "обязательно",
        "сделат" | "сдлеать" => "сделать",
        "извени" => "извини",
        "програма" | "програмам" => "программа",
        "опечтка" | "опечтака" | "опчечатка" | "опечакта" => {
            "опечатка"
        }
        "тескт" | "текстт" | "ткест" => "текст",
        "исправитьь" | "испрвить" => "исправить",
        "работет" | "рабоатет" | "работате" => "работает",
        "тееб" => "тебе",
        "очнеь" | "очнь" => "очень",
        "хочуь" => "хочу",
        "teh" | "hte" | "thhe" => "the",
        "adn" | "nad" => "and",
        "wiht" | "wtih" => "with",
        "thsi" | "tihs" => "this",
        "taht" | "thta" => "that",
        "yuo" | "oyu" => "you",
        "helllo" | "heloo" | "hellp" | "hlelo" | "helol" | "helo" => "hello",
        "wrold" | "wolrd" | "wrld" => "world",
        "becuase" | "beacuse" | "becasue" => "because",
        "recieve" | "recive" => "receive",
        "seperate" => "separate",
        "definately" => "definitely",
        "wierd" => "weird",
        "tommorow" | "tommorrow" | "tomorow" => "tomorrow",
        "freind" => "friend",
        "langauge" => "language",
        "thnaks" | "thankss" | "thansk" | "tahnks" => "thanks",
        "pleaes" | "plesae" | "plese" | "pleese" => "please",
        "exampel" | "exmaple" => "example",
        "speeling" | "speling" => "spelling",
        "errror" => "error",
        "mispell" => "misspell",
        "adress" => "address",
        "woudl" => "would",
        "shoudl" => "should",
        "coudl" => "could",
        _ => return None,
    })
}

const WORDS: &str = "привет здравствуйте спасибо пожалуйста как дела что это где кто когда почему \
        хорошо отлично сегодня сейчас завтра вчера очень давай проверить проверка текст пример \
        работа работает приветствую добрый день вечер утро пока всегда новый новая можно нужно \
        будет быть только для все ещё еще тебя меня тебе мне или нет так здесь есть мир тест слово \
        hello world this that what where when how there thanks thank please good morning evening \
        test text example keyboard english russian with from have will the you are and for";
fn familiar(word: &str) -> bool {
    WORDS.split_ascii_whitespace().any(|w| w == word)
}

// A missing letter, a repeat, or a swap in a familiar word can occur
// together with a wrong layout. Discard ambiguous matches.
fn layout_typo(swapped: &str, language: Language) -> Option<&'static str> {
    if let Some(word) = common_typo(swapped) {
        return (!word.contains(' ')).then_some(word);
    }
    let input: Vec<_> = swapped.chars().collect();
    if input.len() < 5 {
        return None;
    }
    let mut candidates = WORDS.split_ascii_whitespace().filter(|word| {
        if !word.starts_with(|c| language.accepts(c)) {
            return false;
        }
        let length = word.chars().count();
        if length.abs_diff(input.len()) > 1 {
            return false;
        }
        let chars: Vec<_> = word.chars().collect();
        let same = input.iter().zip(&chars).take_while(|(a, b)| a == b).count();
        let (a, b) = (&input[same..], &chars[same..]);
        match a.len().cmp(&b.len()) {
            std::cmp::Ordering::Less => a == &b[1..],
            std::cmp::Ordering::Greater => same > 0 && a[0] == input[same - 1] && &a[1..] == b,
            std::cmp::Ordering::Equal => {
                a.len() >= 2 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..]
            }
        }
    });
    let best = candidates.next()?;
    candidates.next().is_none().then_some(best)
}

pub(crate) fn case_like(original: &str, mut correction: String) -> String {
    if original
        .chars()
        .filter(|c| c.is_alphabetic())
        .all(char::is_uppercase)
    {
        return correction.to_uppercase();
    }
    if original.starts_with(char::is_uppercase) {
        let first = correction.remove(0);
        correction.insert(0, first.to_uppercase().next().unwrap());
    }
    correction
}

// A following letter can reach the editor while the previous word is
// being checked. Translate it only if the keyboard is switching languages.
pub fn continuation(text: &str, language: Language) -> String {
    text.chars()
        .map(|ch| {
            let lower = ch.to_lowercase().next().unwrap_or(ch);
            let Some(key) = transliterate(&lower.to_string(), language.opposite())
                .and_then(|s| s.chars().next())
                .filter(|&v| language.accepts(v))
            else {
                return ch;
            };
            if ch.is_uppercase() {
                key.to_uppercase().next().unwrap_or(key)
            } else {
                key
            }
        })
        .collect()
}

pub fn related(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    if a == b {
        return true;
    }
    let from = if a.is_ascii() { En } else { Ru };
    let lang = if b.is_ascii() { En } else { Ru };
    if lang != from {
        return transliterate(&a, from).is_some_and(|s| {
            s == b || (s.chars().count() >= 5 && Model::new(lang).near_word(&s, &b))
        });
    }
    Model::new(lang).near_word(&a, &b)
}

// Less common terms absent from some offline spelling dictionaries.
const TERMS_RU: &str = "автоисправление автозамена автокоррекция самообучение самообучения
    орфография орфографии пунктуация раскладка раскладку раскладки переключение переключения
    переключается переключает переключать исправление исправления исправляется исправлять исправлялась
    исправляются исправляет приложение приложении приложения программу программы программирование
    клавиатуры клавиатура клавиатуре пользователь пользователей пользователями разработчик разработчики
    сообщение сообщения сообщении сообщений текстовый текстовом автоматически автоматическое
    автоматический браузер браузере браузера мессенджер мессенджере компьютер компьютера компьютере
    опечатка опечатки опечаток пропущенная пропущенные дублирование перезапуска перезапуск
    полупрозрачная полупрозрачной анимация анимации оперативной настройках настройки
    автозапуск автозапуска уведомления уведомлений подключение соединение доступность
    обновление загрузка установить удалить запустить открыть закрыть скопировать
    отправить документ документы документами библиотека фотография фотографию изображение
    изображений расписание выходные воскресенье понедельник вторник среда четверг пятница
    суббота получается получилось кажется почему сегодня сейчас вчера ребёнок ребёнка
    здравствуйте доброе добрый утро вечер большое благодарю пожалуйста спасибо извините
    конечно обязательно действительно интересно возможно наверное например посмотреть
    проверить написать прочитать ответить нравится понравилось понимаешь понимаете
    подскажите скажите расскажите напишите сделайте отправьте пришлите работать работаю
    работаем работаешь встречаемся встретимся договорились неделя следующий следующая
    следующей сентября октября ноября декабря
    вопрос вопроса ответ ответа музыка музыку пример примеры помощь помощи встреча
    вечером хороший замечательный прекрасный настоящий путешествие
    рассказывать рассказать получать проблема проблемы давайте давай найти ищу учитель
    магазин покупки минута минуту поэтому иногда товарищ скорость набора буквы буква
    нажал нажать печатать печатаю быстро аккуратно упражнение упражнения предложение";

// Frequent technology words are often missing or rare in the general corpus.
const TECH: &str = "клавиатура клавиатуру клавиатуре клавиатуры клавиатурой клавиатур клавиатурах
    клавиша клавиши клавишу клавишами тренажёр тренажёра тренажёре тренажер тренажера тренажере
    компьютер компьютера компьютере компьютерный ноутбук ноутбука ноутбуке монитор монитора
    браузер браузера браузере сервер сервера сервере серверов сканер принтер драйвер драйвера драйверы
    интерфейс интерфейса интерфейсе интернет интернета интернете смартфон смартфона смартфоне
    скриншот скриншота скриншоты скриншотов скриншотом скриншотами скринкаст
    мессенджер мессенджера мессенджере менеджер менеджера менеджмент маркетинг маркетинга
    контент контента контентом дизайн дизайна дизайнер дизайнера блогер блогеры блогера
    фидбек фидбэк дедлайн дедлайна дедлайны митинг митинга брифинг стартап стартапа стартапы
    стриминг стример подкаст подкасты плейлист плейлиста аккаунт аккаунта аккаунте аккаунты
    офлайн онлайн лайфхак лайфхаки геймпад геймплей геймер геймеры джойстик наушники
    вайфай роутер роутера роутере хостинг хостинга домен домена плагин плагина плагины
    апдейт апдейта бэкап бэкапа бэкенд фронтенд фреймворк фреймворка репозиторий репозитория
    репозитории коммит коммиты коммита пушить релиз релиза дебаг дебаггер компилятор
    программист программиста программисты программирование программирования программа
    разработчик разработчика разработчики приложение приложения приложении раскладка раскладки
    раскладку автозамена автозамены автоисправление исправление исправления переключение";

fn tech(word: &str) -> bool {
    TECH.split_ascii_whitespace().any(|w| w == word)
}

fn technical_typo(s: &str) -> Option<String> {
    let source: Vec<_> = s.chars().collect();
    if source.len() < 5 {
        return None;
    }
    let mut found = None;
    let mut best = 0;
    for word in TERMS_RU.split_ascii_whitespace() {
        let n = word.chars().count();
        if source.len().abs_diff(n) > 1 {
            continue;
        }
        let chars: Vec<_> = word.chars().collect();
        let k = source
            .iter()
            .zip(&chars)
            .take_while(|(a, b)| a == b)
            .count();
        let matches = if source.len() == n {
            k + 1 < n
                && source[k] == chars[k + 1]
                && source[k + 1] == chars[k]
                && source[k + 2..] == chars[k + 2..]
        } else if source.len() > n {
            k > 0 && source[k] == source[k - 1] && source[k + 1..] == chars[k..]
        } else {
            source[k..] == chars[k + 1..]
        };
        if matches {
            let priority = if source.len() > n {
                3
            } else if source.len() == n {
                2
            } else {
                1
            };
            if priority > best {
                best = priority;
                found = Some(word);
            } else if priority == best {
                found = None;
            }
        }
    }
    found.map(str::to_owned)
}

fn protected(s: &str) -> bool {
    const TERMS: &str = "fastkey windows microsoft apple яндекс google telegram телеграм телеграмм ватсап whatsapp вконтакте \
        firefox chrome chromium opera safari ios android discord youtube github gitlab rust cargo linux ubuntu macos \
        docker python javascript typescript kotlin mysql sqlite postgresql openai chatgpt codex wifi bluetooth \
        winapi excel outlook powerpoint notion obsidian photoshop steam zoom slack gmail localhost qwerty";
    TERMS.split_ascii_whitespace().any(|term| term == s)
}

// Repair a single visually identical letter from the other alphabet.
fn mixed(word: &str, db: &impl Dictionary) -> Option<String> {
    const LATIN: &str = "aceopxy";
    const CYRILLIC: &str = "асеорху";
    if word.chars().count() < 5 {
        return None;
    }
    for (from, to, lang) in [(LATIN, CYRILLIC, Ru), (CYRILLIC, LATIN, En)] {
        let mut count = 0;
        let fixed: String = word
            .chars()
            .map(|c| {
                if let Some(i) = from.chars().position(|v| v == c) {
                    count += 1;
                    to.chars().nth(i).unwrap()
                } else {
                    c
                }
            })
            .collect();
        if count == 1
            && fixed.chars().all(|c| lang.accepts(c))
            && (Model::new(lang).frequency(&fixed) >= 64 || db.known(lang, &fixed) == Some(true))
        {
            return Some(fixed);
        }
    }
    None
}

// A layout switch one keystroke too early or too late. Keep the
// surrounding alphabet and require a verified destination word.
fn stray_key(s: &str, db: &impl Dictionary) -> Option<String> {
    if s.chars().count() < 5 {
        return None;
    }
    for lang in [Ru, En] {
        let other = lang.opposite();
        let mut foreign = s.char_indices().filter(|(_, ch)| !lang.accepts(*ch));
        let Some((i, ch)) = foreign.next() else {
            continue;
        };
        if !other.accepts(ch) || foreign.next().is_some() {
            continue;
        }
        let key = transliterate(&ch.to_string(), other)?;
        if !key.chars().all(|c| lang.accepts(c)) {
            continue;
        }
        let mut fixed = s.to_owned();
        fixed.replace_range(i..i + ch.len_utf8(), &key);
        if familiar(&fixed)
            || (lang == Ru && tech(&fixed))
            || TERMS_RU.split_ascii_whitespace().any(|w| w == fixed)
            || Model::new(lang).frequency(&fixed) >= 65
            || db.known(lang, &fixed) == Some(true)
        {
            return Some(fixed);
        }
    }
    None
}

// A repeated keystroke can hide a familiar misspelling. Try removing
// at most two repeats, and accept only a single consistent correction.
fn repeated_typo(s: &str) -> Option<&'static str> {
    let mut previous = None;
    let repeats: Vec<_> = s
        .char_indices()
        .filter_map(|(i, c)| (previous.replace(c) == Some(c)).then_some(i))
        .collect();
    if repeats.is_empty() || repeats.len() > 3 {
        return None;
    }
    let mut result = None;
    for mask in 1usize..(1 << repeats.len()) {
        if mask.count_ones() > 2 {
            continue;
        }
        let mut candidate = s.to_owned();
        for (i, &pos) in repeats.iter().enumerate().rev() {
            if mask & (1 << i) != 0 {
                candidate.remove(pos);
            }
        }
        let fixed = if let Some(word) = common_typo(&candidate) {
            word
        } else if let Some(word) = WORDS
            .split_ascii_whitespace()
            .chain(TERMS_RU.split_ascii_whitespace())
            .chain(TECH.split_ascii_whitespace())
            .find(|w| *w == candidate)
        {
            word
        } else {
            continue;
        };
        if result.replace(fixed).is_some_and(|prior| prior != fixed) {
            return None;
        }
    }
    result
}

fn word_fix(
    db: &impl Dictionary,
    original: &str,
    previous: &str,
    opts: Options,
) -> Option<(String, Option<Language>)> {
    let len = original.chars().count();
    if !(2..=MAX_WORD).contains(&len) {
        return None;
    }
    let lower = original.to_lowercase();
    // The Shift key was released one character late.
    if opts.spelling
        && len >= 5
        && original.chars().take(2).all(char::is_uppercase)
        && original.chars().skip(2).all(char::is_lowercase)
        && lower.chars().all(|ch| Ru.accepts(ch))
        && (familiar(&lower)
            || Model::new(Ru).frequency(&lower) >= 70
            || TERMS_RU.split_ascii_whitespace().any(|w| w == lower))
    {
        return Some((case_like(original, lower), None));
    }
    if protected(&lower) || tech(&lower) || TERMS_RU.split_ascii_whitespace().any(|w| w == lower) {
        return None;
    }
    let letters = original.chars().filter(|c| c.is_alphabetic());
    if letters.clone().count() < 2 {
        return None;
    }
    let all_caps = letters.clone().all(char::is_uppercase);
    if !all_caps && letters.skip(1).any(char::is_uppercase) {
        return None;
    }
    let from = if lower.chars().all(|c| Ru.accepts(c)) {
        Ru
    } else if lower
        .chars()
        .all(|c| En.accepts(c) || "`[];',.".contains(c))
    {
        En
    } else if opts.spelling && !all_caps {
        let visual = mixed(&lower, db);
        let physical = if opts.layout {
            stray_key(&lower, db)
        } else {
            None
        };
        if matches!((&visual,&physical),(Some(a),Some(b)) if a!=b) {
            return None;
        }
        return visual.or(physical).map(|w| (case_like(original, w), None));
    } else {
        return None;
    };
    // Only unambiguous lowercase pairs. Leave initials, acronyms and real
    // short English words (e.g. "vs", "he", "go") untouched.
    if len == 2 {
        if opts.layout
            && !all_caps
            && matches!(
                lower.as_str(),
                "lf" | "yt" | "ns" | "jy" | "ds" | "pf" | "gj" | "yf" | "bv" | "щл"
            )
        {
            return Some((
                case_like(original, transliterate(&lower, from)?),
                opts.switch.then_some(from.opposite()),
            ));
        }
        return None;
    }
    let plain = lower.chars().all(|c| from.accepts(c));
    if familiar(&lower) {
        return None;
    }
    let fix = if opts.spelling && plain {
        common_typo(&lower)
    } else {
        None
    };
    let model = Model::new(from);
    if fix.is_none() && plain && model.frequency(&lower) >= 48 {
        return None;
    }
    let known = if plain { db.known(from, &lower) } else { None };
    if known == Some(true) {
        return None;
    }
    let to = from.opposite();
    if opts.layout
        && fix.is_none()
        && let Some(swapped) = transliterate(&lower, from)
        && swapped.chars().all(|c| to.accepts(c))
    {
        let frequency = Model::new(to).frequency(&swapped);
        let exact = familiar(&swapped)
            || (to == Ru && tech(&swapped))
            || (len == 3 && !all_caps && known == Some(false) && frequency >= 90)
            || (len >= 4 && frequency >= 64);
        let typo = if opts.spelling && len >= 5 && !exact {
            layout_typo(&swapped, to).or_else(|| {
                if to == Ru {
                    Model::new(Ru).technical(&swapped, true)
                } else {
                    None
                }
            })
        } else {
            None
        };
        if let Some(fixed) = typo {
            return Some((
                case_like(original, fixed.to_owned()),
                opts.switch.then_some(to),
            ));
        }
        if exact
            || (len >= 4
                && (!plain || known == Some(false))
                && db.known(to, &swapped) == Some(true))
        {
            return Some((case_like(original, swapped), opts.switch.then_some(to)));
        }
    }
    if !plain || !opts.spelling || (all_caps && len < 5) {
        return None;
    }
    let fixed = match fix {
        Some(typo) => typo.to_string(),
        None if len >= 4 && !all_caps => {
            if from == Ru
                && len >= 7
                && let Some(fixed) = repeated_typo(&lower)
            {
                return Some((case_like(original, fixed.to_owned()), None));
            }
            if from == Ru
                && let Some(term) = technical_typo(&lower)
                    .or_else(|| model.technical(&lower, false).map(str::to_owned))
            {
                if term.starts_with(&lower) {
                    model.suggest(db, &lower, previous).unwrap_or(term)
                } else {
                    term
                }
            } else {
                model.suggest(db, &lower, previous)?
            }
        }
        _ => return None,
    };
    Some((case_like(original, fixed), None))
}

// 'context' ends at the caret. Never strip an arbitrary suffix from a URL or identifier.
pub fn propose(db: &impl Dictionary, context: &str, key: char, opts: Options) -> Option<Change> {
    if key != ' ' {
        return None;
    }
    let text = context.strip_suffix(key)?;
    let token = text
        .rsplit(|c: char| c.is_whitespace() || "(«“\"".contains(c))
        .next()?;
    if token.is_empty()
        || token
            .chars()
            .any(|c| c.is_ascii_digit() || "@_/\\#-+&=".contains(c))
    {
        return None;
    }
    // Try the full token first because ',' and '.' also encode Russian letters.
    let previous = text[..text.len() - token.len()]
        .rsplit(['.', '!', '?', '…', ';', ':', '\n', '\r'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let (after, layout) = word_fix(db, token, &previous, opts).or_else(|| {
        let word = token.trim_end_matches(|c| DELIMITERS.contains(c));
        if word == token || token.len() - word.len() > 6 {
            return None;
        }
        let (mut after, layout) = word_fix(db, word, &previous, opts)?;
        after.push_str(&token[word.len()..]);
        Some((after, layout))
    })?;
    Some(Change {
        before: format!("{token}{key}"),
        after: format!("{after}{key}"),
        layout,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod evaluation;
