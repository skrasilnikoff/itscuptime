import AppKit
import ServiceManagement

// MARK: - Schedule

enum Mode: String {
    case m5010, m4515, m4020
    var breakMinute: Int {
        switch self {
        case .m5010: return 50
        case .m4515: return 45
        case .m4020: return 40
        }
    }
    var breakLen: Int { 60 - breakMinute }
    var title: String {
        switch self {
        case .m5010: return "50/10"
        case .m4515: return "45/15"
        case .m4020: return "40/20"
        }
    }
}

struct Config {
    var mode: Mode = .m5010
    var startHour = 9
    var endHour = 18
    var workWeekends = false   // Saturday and Sunday are off by default
    var lunchEnabled = false
    var lunchStart = 13 * 60   // minutes since midnight
    var lunchEnd = 14 * 60

    /// Settings come from UserDefaults, which any of the user's processes can write to:
    /// out-of-range values would cause an overflow or an infinite loop in phase().
    func sanitized() -> Config {
        var c = self
        if !(0...23).contains(c.startHour) || !(1...24).contains(c.endHour) || c.startHour >= c.endHour {
            c.startHour = 9; c.endHour = 18
        }
        if !(0...1440).contains(c.lunchStart) || !(0...1440).contains(c.lunchEnd) || c.lunchStart >= c.lunchEnd {
            c.lunchStart = 13 * 60; c.lunchEnd = 14 * 60
        }
        return c
    }
}

/// Saved end of a manual break: only in the future and at most an hour away (NaN and infinity are rejected too).
func validPreviewEnd(_ d: Date?, now: Date) -> Date? {
    guard let d else { return nil }
    let left = d.timeIntervalSince(now)
    return left > 0 && left <= 3600 ? d : nil
}

/// Interface language: the one chosen in the menu, or the system one (code == nil).
enum L10n {
    static let available = Bundle.main.localizations.filter { $0 != "Base" }.sorted { name($0) < name($1) }
    private static var bundle = Bundle.main
    private(set) static var code: String?

    /// The code comes from UserDefaults, so we accept only languages bundled with the app.
    static func select(_ c: String?) {
        code = c.flatMap { available.contains($0) ? $0 : nil }
        bundle = code.flatMap { Bundle.main.path(forResource: $0, ofType: "lproj") }.flatMap { Bundle(path: $0) } ?? .main
    }
    static func string(_ key: String) -> String { bundle.localizedString(forKey: key, value: nil, table: nil) }
    static var locale: Locale { Locale(identifier: code ?? Bundle.main.preferredLocalizations.first ?? "en") }
    /// The language's name in that language.
    static func name(_ c: String) -> String {
        let l = Locale(identifier: c)
        return (l.localizedString(forLanguageCode: c) ?? c).capitalized(with: l)
    }
}

/// A string from Resources/<language>.lproj; the key is the English text.
func tr(_ key: String, _ args: CVarArg...) -> String {
    let s = L10n.string(key)
    return args.isEmpty ? s : String(format: s, arguments: args)
}

func hhmm(_ minutes: Int) -> String { String(format: "%d:%02d", minutes / 60, minutes % 60) }

/// Saturday or Sunday in the local calendar.
func isWeekend(_ d: Date, calendar cal: Calendar = .current) -> Bool {
    let wd = cal.component(.weekday, from: d)   // 1 = Sunday, 7 = Saturday
    return wd == 1 || wd == 7
}

/// A day off, when the app does not run breaks.
func isDayOff(_ d: Date, config: Config, calendar cal: Calendar = .current) -> Bool {
    !config.workWeekends && isWeekend(d, calendar: cal)
}

enum Phase: Equatable {
    case working(nextBreak: Date)
    case onBreak(end: Date)
    case offHours(nextBreak: Date)
    /// Last work hour: no more breaks, work until the end of the day (dayEnd); the next break is nextBreak.
    case lastHour(dayEnd: Date, nextBreak: Date)
}

/// Breaks are aligned to the clock: they start at HH:breakMinute and end at (HH+1):00,
/// for HH from startHour to endHour-2 inclusive. There is no break in the last work hour (endHour-1).
func phase(at now: Date, config: Config, calendar cal: Calendar = .current) -> Phase {
    let m = config.mode.breakMinute
    let h = cal.component(.hour, from: now)
    let startOfHour = cal.dateInterval(of: .hour, for: now)!.start
    func at(_ base: Date, hours: Int = 0, minutes: Int = 0) -> Date {
        cal.date(byAdding: DateComponents(hour: hours, minute: minutes), to: base)!
    }
    /// First break on the nearest work day after `day` (days off are skipped).
    func nextDayBreak(after day: Date) -> Date {
        var d = cal.date(byAdding: .day, value: 1, to: cal.startOfDay(for: day))!
        while isDayOff(d, config: config, calendar: cal) {
            d = cal.date(byAdding: .day, value: 1, to: d)!
        }
        var k = config.startHour
        while k <= config.endHour - 2 {
            if let bs = validBreak(at(d, hours: k)) { return bs }
            k += 1
        }
        return at(d, hours: config.startHour, minutes: m)
    }
    if isDayOff(now, config: config, calendar: cal) {
        return .offHours(nextBreak: nextDayBreak(after: now))
    }
    /// Start of the break in the hour that begins at hs, or nil if the break is skipped because of lunch:
    /// a break in the hour before lunch and a break that overlaps lunch (including one that is running when lunch ends) are not shown.
    func validBreak(_ hs: Date) -> Date? {
        let bs = at(hs, minutes: m)
        guard config.lunchEnabled else { return bs }
        let be = at(hs, hours: 1)
        let day = cal.startOfDay(for: hs)
        let ls = at(day, minutes: config.lunchStart), le = at(day, minutes: config.lunchEnd)
        if bs < le && be > ls.addingTimeInterval(-3600) { return nil }
        return bs
    }
    if h >= config.startHour && h < config.endHour {
        if h < config.endHour - 1, let bs = validBreak(startOfHour) {
            if now >= bs { return .onBreak(end: at(startOfHour, hours: 1)) }
            return .working(nextBreak: bs)
        }
        var k = h + 1
        while k <= config.endHour - 2 {
            if let bs = validBreak(at(cal.startOfDay(for: now), hours: k)) { return .working(nextBreak: bs) }
            k += 1
        }
        return .lastHour(dayEnd: at(cal.startOfDay(for: now), hours: config.endHour),
                         nextBreak: nextDayBreak(after: now))
    }
    if h < config.startHour {
        return .offHours(nextBreak: at(cal.startOfDay(for: now), hours: config.startHour, minutes: m))
    }
    return .offHours(nextBreak: nextDayBreak(after: now))
}

/// End of lunch if it is lunchtime on a work day, otherwise nil. Lunch entirely outside work hours does not count.
func lunchEndDate(at now: Date, config: Config, calendar cal: Calendar = .current) -> Date? {
    guard config.lunchEnabled, !isDayOff(now, config: config, calendar: cal),
          config.lunchStart < config.endHour * 60, config.lunchEnd > config.startHour * 60 else { return nil }
    let day = cal.startOfDay(for: now)
    let start = cal.date(byAdding: .minute, value: config.lunchStart, to: day)!
    let end = cal.date(byAdding: .minute, value: config.lunchEnd, to: day)!
    return now >= start && now < end ? end : nil
}

/// Start of today's lunch if it is the next event of the work day (it comes before the next break), otherwise nil.
func lunchStartDate(at now: Date, config: Config, calendar cal: Calendar = .current) -> Date? {
    guard config.lunchEnabled, config.lunchStart < config.endHour * 60 else { return nil }
    let start = cal.date(byAdding: .minute, value: config.lunchStart, to: cal.startOfDay(for: now))!
    guard now < start else { return nil }
    switch phase(at: now, config: config, calendar: cal) {
    case .working(let nb): return start < nb ? start : nil
    case .lastHour: return start
    case .onBreak, .offHours: return nil
    }
}

func mmss(_ seconds: TimeInterval) -> String {
    let s = max(0, Int(seconds.rounded(.up)))
    if s >= 3600 { return String(format: "%d:%02d:%02d", s / 3600, (s % 3600) / 60, s % 60) }
    return String(format: "%02d:%02d", s / 60, s % 60)
}

func runSelfTest() -> Int32 {
    let cal = Calendar.current
    let f = DateFormatter(); f.dateFormat = "yyyy-MM-dd HH:mm:ss"; f.calendar = cal
    let tf = DateFormatter(); tf.dateFormat = "HH:mm:ss"; tf.calendar = cal
    let times = ["08:00:00", "09:10:00", "09:49:59", "09:55:00", "17:58:00", "18:30:00"]
    var failures = 0
    func check(_ c: Bool, _ msg: String) { if !c { failures += 1; print("  FAIL: \(msg)") } }
    for mode in [Mode.m5010, .m4515, .m4020] {
        let cfg = Config(mode: mode)
        print("=== Режим \(mode.title), рабочие часы 9–18 ===")
        for t in times {
            let now = f.date(from: "2026-12-14 " + t)!
            let line: String
            switch phase(at: now, config: cfg, calendar: cal) {
            case .working(let nb):
                line = "работа, следующий перерыв в \(tf.string(from: nb)), через \(mmss(nb.timeIntervalSince(now)))"
            case .onBreak(let end):
                line = "ПЕРЕРЫВ, конец перерыва в \(tf.string(from: end)), через \(mmss(end.timeIntervalSince(now)))"
            case .offHours(let nb):
                line = "вне рабочих часов, следующий перерыв \(f.string(from: nb))"
            case .lastHour(let de, let nb):
                line = "последний час, до конца дня \(tf.string(from: de)), следующий перерыв \(f.string(from: nb))"
            }
            print("  \(t)  →  \(line)")
            let bm = mode.breakMinute
            let hh = Int(t.prefix(2))!, mi = Int(t.dropFirst(3).prefix(2))!
            let p = phase(at: now, config: cfg, calendar: cal)
            if hh == 17 {
                if case .lastHour = p {} else { check(false, "\(t) — последний рабочий час, без перерыва") }
            } else if hh >= 9 && hh < 18 && mi >= bm {
                check(p == .onBreak(end: cal.dateInterval(of: .hour, for: now)!.start.addingTimeInterval(3600)), "\(t) должен быть перерыв")
            } else if hh >= 9 && hh < 18 {
                if case .working = p {} else { check(false, "\(t) должна быть работа") }
            } else {
                if case .offHours = p {} else { check(false, "\(t) должно быть вне часов") }
            }
        }
    }
    // 40/20: extra moments and switching the mode during a break
    print("=== 40/20: дополнительные проверки ===")
    func isBreak(_ t: String, _ mode: Mode, endHour: Int = 18) -> Bool {
        let now = f.date(from: "2026-12-14 " + t)!
        if case .onBreak = phase(at: now, config: Config(mode: mode, endHour: endHour), calendar: cal) { return true }
        return false
    }
    func report(_ t: String, _ mode: Mode, endHour: Int = 18) {
        let now = f.date(from: "2026-12-14 " + t)!
        let line: String
        switch phase(at: now, config: Config(mode: mode, endHour: endHour), calendar: cal) {
        case .working(let nb): line = "работа, следующий перерыв в \(tf.string(from: nb))"
        case .onBreak(let end): line = "ПЕРЕРЫВ, конец перерыва в \(tf.string(from: end)), через \(mmss(end.timeIntervalSince(now)))"
        case .offHours(let nb): line = "вне рабочих часов, следующий перерыв \(f.string(from: nb))"
        case .lastHour(let de, let nb): line = "последний час, до конца дня \(tf.string(from: de)), следующий перерыв \(f.string(from: nb))"
        }
        print("  \(mode.title)  \(t)  →  \(line)")
    }
    for t in ["09:39:59", "09:40:00", "09:42:00", "16:40:00", "16:59:59", "17:00:00"] {
        report(t, .m4020)
    }
    check(!isBreak("09:39:59", .m4020), "09:39:59 в 40/20 ещё работа")
    check(isBreak("09:40:00", .m4020), "09:40:00 в 40/20 перерыв")
    check(isBreak("16:59:59", .m4020), "16:59:59 в 40/20 перерыв (часы до 18)")
    check(!isBreak("17:00:00", .m4020), "17:00:00 — последний час при часах до 18, перерыва нет")
    // mode switch at 09:42: 40/20 is on break, 45/15 and 50/10 are still working
    print("  смена режима в 09:42:00:")
    for m in [Mode.m4020, .m4515, .m5010] { report("09:42:00", m) }
    check(isBreak("09:42:00", .m4020) && !isBreak("09:42:00", .m4515) && !isBreak("09:42:00", .m5010),
          "09:42: перерыв только в 40/20")
    // mode switch at 09:47: break in 40/20 and 45/15, work in 50/10
    print("  смена режима в 09:47:00:")
    for m in [Mode.m4020, .m4515, .m5010] { report("09:47:00", m) }
    check(isBreak("09:47:00", .m4020) && isBreak("09:47:00", .m4515) && !isBreak("09:47:00", .m5010),
          "09:47: перерыв в 40/20 и 45/15")
    // work hours 9–17: no break at 16:40, already outside work hours at 17:42
    print("  рабочие часы 9–17:")
    report("16:42:00", .m4020, endHour: 17)
    report("17:42:00", .m4020, endHour: 17)
    check(!isBreak("16:42:00", .m4020, endHour: 17), "16:42 при часах 9–17 — последний час, перерыва нет")
    check(!isBreak("17:42:00", .m4020, endHour: 17), "17:42 при часах 9–17 вне часов")
    check(Mode(rawValue: "m4020") == .m4020, "режим 40/20 сохраняется/читается из UserDefaults по rawValue")

    // weekends
    print("=== Выходные (по умолчанию не работаем) ===")
    // 2026-12-18 is Friday, 19 is Saturday, 20 is Sunday, 21 is Monday
    func ph(_ stamp: String, _ mode: Mode, weekends: Bool = false, startHour: Int = 9, endHour: Int = 18) -> Phase {
        phase(at: f.date(from: stamp)!, config: Config(mode: mode, startHour: startHour, endHour: endHour, workWeekends: weekends), calendar: cal)
    }
    func desc(_ p: Phase) -> String {
        switch p {
        case .working(let nb): return "работа, следующий перерыв \(f.string(from: nb))"
        case .onBreak(let end): return "ПЕРЕРЫВ, конец \(f.string(from: end))"
        case .offHours(let nb): return "вне рабочих часов, следующий перерыв \(f.string(from: nb))"
        case .lastHour(_, let nb): return "последний час, следующий перерыв \(f.string(from: nb))"
        }
    }
    func nextIs(_ p: Phase, _ stamp: String) -> Bool {
        let want = f.date(from: stamp)!
        switch p {
        case .working(let nb), .offHours(let nb): return nb == want
        case .lastHour(_, let nb): return nb == want
        case .onBreak: return false
        }
    }
    check(cal.component(.weekday, from: f.date(from: "2026-12-18 12:00:00")!) == 6, "18.12.2026 — пятница")
    for mode in [Mode.m5010, .m4515, .m4020] {
        let fri = ph("2026-12-18 17:30:00", mode, endHour: 17)   // work hours end at 17:00
        let sat = ph("2026-12-19 10:45:00", mode)
        let sun = ph("2026-12-20 10:45:00", mode)
        let mon = "2026-12-21 09:" + String(format: "%02d", mode.breakMinute) + ":00"
        print("  \(mode.title)  пт 17:30 → \(desc(fri))")
        print("  \(mode.title)  сб 10:45 → \(desc(sat))")
        print("  \(mode.title)  вс 10:45 → \(desc(sun))")
        if case .offHours = fri {} else { check(false, "пт 17:30 вне часов") }
        check(nextIs(fri, mon), "\(mode.title): пт 17:30 → следующий перерыв в понедельник \(mon)")
        if case .onBreak = sat { check(false, "\(mode.title): сб 10:45 не должен быть перерывом") }
        check(nextIs(sat, mon), "\(mode.title): сб 10:45 → следующий перерыв в понедельник \(mon)")
        check(nextIs(sun, mon), "\(mode.title): вс 10:45 → следующий перерыв в понедельник \(mon)")
        // with weekends turned on, Sunday is a regular day
        let sunOn = ph("2026-12-20 10:55:00", mode, weekends: true)
        print("  \(mode.title)  вс 10:55, работать в выходные → \(desc(sunOn))")
        if case .onBreak = sunOn {} else { check(false, "\(mode.title): вс 10:55 с галочкой должен быть перерыв") }
        let sunOnWork = ph("2026-12-20 10:30:00", mode, weekends: true)
        if case .working = sunOnWork {} else { check(false, "\(mode.title): вс 10:30 с галочкой — работа") }
    }
    // Fri→Sat transition in 40/20 with work hours until 24:00: Friday 23:50 is the last hour (no break), Saturday 00:00 is a day off
    let friLate = ph("2026-12-18 23:50:00", .m4020, endHour: 24)
    let satMid = ph("2026-12-19 00:00:00", .m4020, endHour: 24)
    print("  40/20, часы до 24: пт 23:50 → \(desc(friLate))")
    print("  40/20, часы до 24: сб 00:00 → \(desc(satMid))")
    if case .lastHour = friLate {} else { check(false, "пт 23:50 40/20 при часах до 24 — последний час, без перерыва") }
    if case .offHours = satMid {} else { check(false, "сб 00:00 — выходной, плашки и звука нет") }
    check(isDayOff(f.date(from: "2026-12-19 00:00:00")!, config: Config()), "сб 00:00 — выходной")
    check(!isDayOff(f.date(from: "2026-12-19 00:00:00")!, config: Config(workWeekends: true)), "с галочкой суббота рабочая")
    check(!isDayOff(f.date(from: "2026-12-18 23:59:00")!, config: Config()), "пятница — рабочий день")

    // last work hour without a break
    print("=== Последний рабочий час без перерыва ===")
    let today = "2026-12-17"   // Thursday
    for mode in [Mode.m5010, .m4515, .m4020] {
        for end in [17, 18] {
            let last = end - 1
            for (hh, mm) in [(last, mode.breakMinute), (last, 59)] {
                let st = String(format: "%@ %02d:%02d:00", today, hh, mm)
                let p = ph(st, mode, endHour: end)
                print("  \(mode.title)  часы до \(end)  \(String(format: "%02d:%02d", hh, mm)) → \(desc(p))")
                if case .lastHour = p {} else { check(false, "\(mode.title) до \(end): \(st) — последний час, перерыва нет") }
            }
            // previous hour: there is a break
            let prev = String(format: "%@ %02d:%02d:00", today, last - 1, mode.breakMinute)
            if case .onBreak = ph(prev, mode, endHour: end) {} else { check(false, "\(mode.title) до \(end): \(prev) — перерыв") }
            // after the previous break, the next one is tomorrow (no more today)
            let after = String(format: "%@ %02d:05:00", today, last)
            let mon = "2026-12-18 09:" + String(format: "%02d", mode.breakMinute) + ":00"
            check(nextIs(ph(after, mode, endHour: end), mon), "\(mode.title) до \(end): после последнего перерыва следующий — завтра \(mon)")
        }
    }
    // lunch 13:00–14:00
    print("=== Обед 13:00–14:00 ===")
    func lc(_ mode: Mode, _ st: Int = 780, _ en: Int = 840) -> Config {
        Config(mode: mode, lunchEnabled: true, lunchStart: st, lunchEnd: en)
    }
    func lph(_ t: String, _ mode: Mode, _ st: Int = 780, _ en: Int = 840) -> Phase {
        phase(at: f.date(from: "2026-12-17 " + t)!, config: lc(mode, st, en), calendar: cal)
    }
    for mode in [Mode.m5010, .m4515, .m4020] {
        let bm = mode.breakMinute
        func tm(_ h: Int) -> String { String(format: "%02d:%02d:30", h, bm) }
        if case .onBreak = lph(tm(11), mode) {} else { check(false, "\(mode.title): 11:\(bm) перерыв до обеда-часа показывается") }
        if case .onBreak = lph(tm(12), mode) { check(false, "\(mode.title): перерыв перед обедом скрыт") }
        if case .onBreak = lph(tm(13), mode) { check(false, "\(mode.title): перерыв при окончании обеда скрыт") }
        if case .onBreak = lph(tm(14), mode) {} else { check(false, "\(mode.title): после обеда перерыв есть") }
        check(nextIs(lph("12:05:00", mode), "2026-12-17 14:" + String(format: "%02d", bm) + ":00"), "\(mode.title): после 12:05 следующий перерыв в 14:\(bm)")
        print("  \(mode.title) 12:05 → \(desc(lph("12:05:00", mode)))")
    }
    // lunch 13:30–14:30: the 12:50 break (hour before lunch) is hidden, 13:50 is hidden, 14:50 is shown
    if case .onBreak = lph("12:55:00", .m5010, 810, 870) { check(false, "обед 13:30: 12:55 скрыт") }
    if case .onBreak = lph("14:55:00", .m5010, 810, 870) {} else { check(false, "обед 13:30–14:30: 14:55 перерыв") }
    check(!isDayOff(f.date(from: "2026-12-17 12:00:00")!, config: lc(.m5010)), "четверг рабочий")
    func le(_ stamp: String) -> Date? { lunchEndDate(at: f.date(from: stamp)!, config: lc(.m4020), calendar: cal) }
    check(le("2026-12-17 13:06:00") == f.date(from: "2026-12-17 14:00:00")!, "13:06 — отсчёт до конца обеда")
    check(le("2026-12-17 12:59:59") == nil && le("2026-12-17 14:00:00") == nil, "вне обеда отсчёта обеда нет")
    check(le("2026-12-19 13:06:00") == nil, "в выходной обеда нет")
    var early = lc(.m5010); early.endHour = 13
    check(lunchEndDate(at: f.date(from: "2026-12-17 13:06:00")!, config: early, calendar: cal) == nil, "обед после конца рабочего дня не считается")
    func ls(_ stamp: String) -> Date? { lunchStartDate(at: f.date(from: stamp)!, config: lc(.m5010), calendar: cal) }
    let lunchAt = f.date(from: "2026-12-17 13:00:00")!
    check(ls("2026-12-17 12:20:00") == lunchAt && ls("2026-12-17 12:55:00") == lunchAt, "12:20 и 12:55 — отсчёт до обеда")
    check(ls("2026-12-17 11:20:00") == nil, "11:20 — сначала перерыв в 11:50")
    check(ls("2026-12-17 11:55:00") == nil, "11:55 — идёт перерыв")
    check(ls("2026-12-17 13:00:00") == nil && ls("2026-12-17 14:05:00") == nil, "обед начался или прошёл")
    check(ls("2026-12-17 08:00:00") == nil && ls("2026-12-19 12:20:00") == nil, "до работы и в выходной отсчёта до обеда нет")
    // corrupted settings
    print("=== Испорченные настройки ===")
    for (s, e) in [(Int.min, Int.min + 1), (0, Int.max), (-5, 10), (18, 9)] {
        let c = Config(startHour: s, endHour: e).sanitized()
        check(c.startHour == 9 && c.endHour == 18, "часы \(s)–\(e) → 9–18")
    }
    for (s, e) in [(Int.min, Int.max), (0, Int.max), (840, 780)] {
        let c = Config(lunchStart: s, lunchEnd: e).sanitized()
        check(c.lunchStart == 780 && c.lunchEnd == 840, "обед \(s)–\(e) → 13:00–14:00")
    }
    let okCfg = Config(startHour: 5, endHour: 24, lunchStart: 660, lunchEnd: 1020).sanitized()
    check(okCfg.startHour == 5 && okCfg.endHour == 24 && okCfg.lunchStart == 660 && okCfg.lunchEnd == 1020,
          "нормальные настройки не меняются")
    let ref = Date(timeIntervalSince1970: 1_800_000_000)
    for bad in [Double.nan, .infinity, 1e300, -1, 3601] {
        check(validPreviewEnd(ref.addingTimeInterval(bad), now: ref) == nil, "previewEnd +\(bad) отбрасывается")
    }
    check(validPreviewEnd(ref.addingTimeInterval(1200), now: ref) != nil, "previewEnd через 20 минут остаётся")
    // translations: every language has the same keys and the same formats (%@, %d), and language selection works
    print("=== Языки ===")
    func table(_ c: String) -> [String: String] {
        Bundle.main.path(forResource: c, ofType: "lproj")
            .flatMap { NSDictionary(contentsOfFile: $0 + "/Localizable.strings") as? [String: String] } ?? [:]
    }
    func formats(_ s: String) -> [String] { s.components(separatedBy: "%").dropFirst().map { String($0.prefix(1)) } }
    let en = table("en")
    check(!en.isEmpty && L10n.available.count == 11, "найдены все 11 языков")
    for c in L10n.available {
        let t = table(c)
        check(Set(t.keys) == Set(en.keys), "\(c): набор строк совпадает с английским")
        for (k, v) in t { check(formats(k) == formats(v), "\(c): формат строки «\(k)»") }
        L10n.select(c)
        check(tr("Quit") == t["Quit"], "\(c): язык переключается")
        print("  \(c)  \(L10n.name(c))  →  \(tr("Language"))")
    }
    L10n.select("../../etc")
    check(L10n.code == nil, "неизвестный язык → системный")
    print(failures == 0 ? "SELFTEST OK" : "SELFTEST FAILED: \(failures)")
    return failures == 0 ? 0 : 1
}

// MARK: - Plaque

/// A panel that does not take focus or activate the app.
final class PlaquePanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

final class Plaque {
    static let size = NSSize(width: 320, height: 156)
    let panel: PlaquePanel
    let effect = NSVisualEffectView()
    private var animToken = 0

    /// Stretchable mask: a rounded rectangle with capInsets.
    static func roundedMask(radius: CGFloat) -> NSImage {
        let side = radius * 2 + 1
        let img = NSImage(size: NSSize(width: side, height: side), flipped: false) { rect in
            NSColor.black.setFill()
            NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
            return true
        }
        img.capInsets = NSEdgeInsets(top: radius, left: radius, bottom: radius, right: radius)
        img.resizingMode = .stretch
        return img
    }

    init() {
        let size = Plaque.size
        panel = PlaquePanel(contentRect: NSRect(origin: .zero, size: size),
                            styleMask: [.borderless, .nonactivatingPanel],
                            backing: .buffered, defer: false)
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.hidesOnDeactivate = false
        panel.isMovableByWindowBackground = true
        panel.isReleasedWhenClosed = false
        panel.animationBehavior = .none
        panel.becomesKeyOnlyIfNeeded = true

        effect.frame = NSRect(origin: .zero, size: size)
        effect.autoresizingMask = [.width, .height]
        effect.material = .hudWindow
        effect.blendingMode = .behindWindow
        effect.state = .active
        effect.wantsLayer = true
        effect.layer?.cornerRadius = 18
        effect.layer?.cornerCurve = .continuous
        effect.layer?.masksToBounds = true
        // layer.cornerRadius does not clip the NSVisualEffectView background; without a mask, square corners show
        effect.maskImage = Plaque.roundedMask(radius: 18)
        effect.layer?.borderWidth = 1
        effect.layer?.borderColor = NSColor.white.withAlphaComponent(0.14).cgColor
        panel.contentView = effect
    }

    var isVisible: Bool { panel.isVisible }

    /// Top right corner of the main screen, below the menu bar, with a 16 pt margin.
    func place() {
        guard let s = NSScreen.screens.first ?? NSScreen.main else { return }
        let vf = s.visibleFrame, w = panel.frame.size
        panel.setFrameOrigin(NSPoint(x: vf.maxX - w.width - 16, y: vf.maxY - w.height - 16))
    }

    func show(animated: Bool = true) {
        animToken += 1
        if panel.isVisible {
            panel.alphaValue = 1
            return
        }
        place()
        panel.alphaValue = animated ? 0 : 1
        panel.orderFrontRegardless()
        panel.invalidateShadow()   // shadow follows the rounded mask
        if animated {
            NSAnimationContext.runAnimationGroup({ ctx in
                ctx.duration = 0.35
                ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                panel.animator().alphaValue = 1
            }, completionHandler: { [weak self] in
                self?.panel.invalidateShadow()
            })
        }
    }

    /// Hide (only for "5 more minutes"; closing is manual).
    func hide() {
        guard panel.isVisible else { return }
        animToken += 1
        let token = animToken
        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = 0.25
            panel.animator().alphaValue = 0
        }, completionHandler: { [weak self] in
            guard let self, self.animToken == token else { return }
            self.panel.orderOut(nil)
        })
    }
}

func label(_ text: String, size: CGFloat, weight: NSFont.Weight, color: NSColor = .labelColor, mono: Bool = false) -> NSTextField {
    let l = NSTextField(labelWithString: text)
    l.font = mono ? NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight) : NSFont.systemFont(ofSize: size, weight: weight)
    l.textColor = color
    l.alignment = .left
    l.lineBreakMode = .byTruncatingTail
    return l
}

// MARK: - App

enum PlaqueState { case hidden, breakShown, workShown }

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    let defaults = UserDefaults.standard
    var statusItem: NSStatusItem!
    var timer: Timer?
    let demo: Bool

    let plaque = Plaque()
    var plaqueState: PlaqueState = .hidden

    let iconView = NSImageView()
    let titleLabel = label("", size: 19, weight: .semibold)
    let subtitleLabel = label("", size: 12, weight: .regular, color: .secondaryLabelColor)
    let countdownLabel = label("00:00", size: 30, weight: .light, mono: true)
    let closeX = NSButton()
    let closeButton = NSButton(title: "", target: nil, action: nil)
    let snoozeButton = NSButton(title: "", target: nil, action: nil)

    /// Key of the break that the user closed by hand while it was running.
    var closedKey: Date?
    /// Key of the break postponed with the "5 more minutes" button, and when to show it again.
    var snoozedKey: Date?
    var snoozeUntil: Date?
    /// The break the app has "seen", so that it can show "Back to work" at :00.
    var trackedKey: Date?
    /// The break plaque is about lunch: lunch is handled as a break whose key is the end of lunch.
    var plaqueIsLunch = false
    /// A break started with "Show break now" outside a real break.
    var previewEnd: Date?
    var demoEnd: Date?

    init(demo: Bool) { self.demo = demo }

    var config: Config {
        get {
            var c = Config()
            if let m = defaults.string(forKey: "mode"), let mm = Mode(rawValue: m) { c.mode = mm }
            if defaults.object(forKey: "startHour") != nil { c.startHour = defaults.integer(forKey: "startHour") }
            if defaults.object(forKey: "endHour") != nil { c.endHour = defaults.integer(forKey: "endHour") }
            c.workWeekends = defaults.bool(forKey: "workWeekends")
            c.lunchEnabled = defaults.bool(forKey: "lunchEnabled")
            if defaults.object(forKey: "lunchStart") != nil { c.lunchStart = defaults.integer(forKey: "lunchStart") }
            if defaults.object(forKey: "lunchEnd") != nil { c.lunchEnd = defaults.integer(forKey: "lunchEnd") }
            return c.sanitized()
        }
        set {
            defaults.set(newValue.mode.rawValue, forKey: "mode")
            defaults.set(newValue.workWeekends, forKey: "workWeekends")
            defaults.set(newValue.startHour, forKey: "startHour")
            defaults.set(newValue.endHour, forKey: "endHour")
            defaults.set(newValue.lunchEnabled, forKey: "lunchEnabled")
            defaults.set(newValue.lunchStart, forKey: "lunchStart")
            defaults.set(newValue.lunchEnd, forKey: "lunchEnd")
        }
    }

    var pausedToday: Bool {
        get { defaults.string(forKey: "pausedDay") == dayKey(Date()) }
        set { defaults.set(newValue ? dayKey(Date()) : nil, forKey: "pausedDay") }
    }
    func dayKey(_ d: Date) -> String {
        // no DateFormatter: this is called on every tick, and creating a formatter is expensive
        let c = Calendar.current.dateComponents([.year, .month, .day], from: d)
        return String(format: "%04d-%02d-%02d", c.year!, c.month!, c.day!)
    }

    func applicationDidFinishLaunching(_ n: Notification) {
        L10n.select(defaults.string(forKey: "language"))
        buildPlaque()
        applyTexts()
        if demo {
            demoEnd = Date().addingTimeInterval(20)
            showBreakContent(remaining: 20)
            timer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.tickDemo() }
            }
            RunLoop.main.add(timer!, forMode: .common)
            return
        }

        makeStatusItem()

        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(woke),
                                                          name: NSWorkspace.didWakeNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(woke),
                                               name: NSApplication.didChangeScreenParametersNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(clockChanged),
                                               name: Notification.Name("NSSystemClockDidChangeNotification"), object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(clockChanged),
                                               name: NSNotification.Name.NSSystemTimeZoneDidChange, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(clockChanged),
                                               name: .NSCalendarDayChanged, object: nil)
        restoreSession()
        tick()
    }

    func makeStatusItem() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let b = statusItem.button {
            let img = NSImage(systemSymbolName: "cup.and.saucer", accessibilityDescription: "It's Cup Time")
                ?? NSImage(systemSymbolName: "timer", accessibilityDescription: "It's Cup Time")
            img?.isTemplate = true
            b.image = img
            b.imagePosition = .imageLeading
            b.font = NSFont.monospacedDigitSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
        }
        let menu = NSMenu()
        menu.delegate = self
        statusItem.menu = menu
    }

    /// macOS 27: after the display wakes, the menu bar item can stop redrawing: its title changes,
    /// but the old countdown stays on screen. So we create the item again.
    @objc func rebuildStatusItem() {
        guard let old = statusItem else { return }
        old.menu = nil
        NSStatusBar.system.removeStatusItem(old)
        makeStatusItem()
        lastStatus = nil
        tick()
    }

    @objc func woke() {
        if plaque.isVisible { plaque.place() }
        tick()
        // wait for the displays to settle; perform runs in the default run loop mode, so an open menu is not closed
        NSObject.cancelPreviousPerformRequests(withTarget: self, selector: #selector(rebuildStatusItem), object: nil)
        perform(#selector(rebuildStatusItem), with: nil, afterDelay: 2)
    }

    /// End of the scheduled break or lunch that is running now.
    func currentRealBreakEnd(_ now: Date = Date()) -> Date? {
        if case .onBreak(let e) = phase(at: now, config: config) { return e }
        return lunchEndDate(at: now, config: config)
    }

    /// The clock, time zone or day changed: break keys are absolute end dates, so after a shift they
    /// will not match the new end. Rebind them to the current break and recalculate.
    @objc func clockChanged() {
        let cur = currentRealBreakEnd()
        if closedKey != nil { closedKey = cur }
        if snoozedKey != nil { snoozedKey = cur; if cur == nil { snoozeUntil = nil } }
        if let t = trackedKey, previewEnd == nil {
            // if the old end has already passed, keep it: tick() will finish the break normally
            trackedKey = (cur == nil && Date() >= t) ? t : cur
        }
        saveSession()
        tick()
    }

    // MARK: plaque state between launches (so that a restart does not bring back a closed plaque)
    struct Session: Equatable { var dates: [Date?]; var state: PlaqueState; var visible: Bool }
    var savedSession: Session?
    func saveSession() {
        // tick() calls this once a second during a break, so write only the changes
        let cur = Session(dates: [closedKey, snoozedKey, snoozeUntil, trackedKey, previewEnd],
                          state: plaqueState, visible: plaque.isVisible)
        guard cur != savedSession else { return }
        savedSession = cur
        let d = defaults
        func put(_ k: String, _ v: Date?) { if let v { d.set(v.timeIntervalSince1970, forKey: k) } else { d.removeObject(forKey: k) } }
        put("s.closedKey", closedKey)
        put("s.snoozedKey", snoozedKey)
        put("s.snoozeUntil", snoozeUntil)
        put("s.trackedKey", trackedKey)
        put("s.previewEnd", previewEnd)
        d.set(plaqueState == .workShown, forKey: "s.workShown")
        d.set(plaqueState == .breakShown && plaque.isVisible, forKey: "s.breakShown")
    }

    func restoreSession() {
        let d = defaults
        func get(_ k: String) -> Date? { d.object(forKey: k) == nil ? nil : Date(timeIntervalSince1970: d.double(forKey: k)) }
        func same(_ a: Date?, _ b: Date?) -> Bool {
            guard let a, let b else { return false }
            return abs(a.timeIntervalSince(b)) < 1
        }
        let now = Date()
        previewEnd = validPreviewEnd(get("s.previewEnd"), now: now)
        let cur = currentBreakKey(now)
        if let c = get("s.closedKey"), same(c, cur) { closedKey = cur }
        if let sk = get("s.snoozedKey"), same(sk, cur), let su = get("s.snoozeUntil"), now < su { snoozedKey = cur; snoozeUntil = su }
        if let cur { trackedKey = cur }
        else if let st = get("s.trackedKey"), now >= st, now.timeIntervalSince(st) < 12 * 3600, d.bool(forKey: "s.breakShown") {
            // the break ended while the app was not running and the break plaque was open → "Back to work"
            trackedKey = st
        }
        if d.bool(forKey: "s.workShown") {
            plaqueState = .workShown
            showWorkContent(silent: true)
        }
    }

    // MARK: building the plaque
    func buildPlaque() {
        let cv = plaque.effect

        closeX.isBordered = false
        closeX.imagePosition = .imageOnly
        if let img = NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: nil) {
            closeX.image = img.withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 15, weight: .regular))
        }
        closeX.contentTintColor = .tertiaryLabelColor
        closeX.target = self
        closeX.action = #selector(closeAction)
        closeX.translatesAutoresizingMaskIntoConstraints = false

        for b in [closeButton, snoozeButton] {
            b.bezelStyle = .rounded
            b.controlSize = .regular
            b.font = NSFont.systemFont(ofSize: 13, weight: .medium)
            b.target = self
        }
        closeButton.action = #selector(closeAction)
        snoozeButton.action = #selector(snoozeAction)

        for v in [iconView, titleLabel, subtitleLabel, countdownLabel, closeButton, snoozeButton] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            cv.addSubview(v)
        }
        cv.addSubview(closeX)

        NSLayoutConstraint.activate([
            closeX.topAnchor.constraint(equalTo: cv.topAnchor, constant: 10),
            closeX.trailingAnchor.constraint(equalTo: cv.trailingAnchor, constant: -10),
            closeX.widthAnchor.constraint(equalToConstant: 18),
            closeX.heightAnchor.constraint(equalToConstant: 18),

            iconView.leadingAnchor.constraint(equalTo: cv.leadingAnchor, constant: 18),
            iconView.topAnchor.constraint(equalTo: cv.topAnchor, constant: 16),
            iconView.widthAnchor.constraint(equalToConstant: 26),
            iconView.heightAnchor.constraint(equalToConstant: 26),

            titleLabel.leadingAnchor.constraint(equalTo: iconView.trailingAnchor, constant: 8),
            titleLabel.centerYAnchor.constraint(equalTo: iconView.centerYAnchor),
            titleLabel.trailingAnchor.constraint(lessThanOrEqualTo: closeX.leadingAnchor, constant: -6),

            subtitleLabel.leadingAnchor.constraint(equalTo: cv.leadingAnchor, constant: 18),
            subtitleLabel.topAnchor.constraint(equalTo: iconView.bottomAnchor, constant: 6),
            subtitleLabel.trailingAnchor.constraint(lessThanOrEqualTo: cv.trailingAnchor, constant: -14),

            countdownLabel.leadingAnchor.constraint(equalTo: cv.leadingAnchor, constant: 18),
            countdownLabel.topAnchor.constraint(equalTo: subtitleLabel.bottomAnchor, constant: 4),

            closeButton.trailingAnchor.constraint(equalTo: cv.trailingAnchor, constant: -14),
            closeButton.bottomAnchor.constraint(equalTo: cv.bottomAnchor, constant: -12),
            snoozeButton.trailingAnchor.constraint(equalTo: closeButton.leadingAnchor, constant: -8),
            snoozeButton.centerYAnchor.constraint(equalTo: closeButton.centerYAnchor),
        ])
    }

    /// Plaque texts in the current language; called when the state or the language changes.
    func applyTexts() {
        closeButton.title = tr("Close")
        closeX.setAccessibilityLabel(tr("Close"))
        snoozeButton.title = tr("5 more minutes")
        switch plaqueState {
        case .breakShown:
            titleLabel.stringValue = tr(plaqueIsLunch ? "Lunch time!" : "It's cup time!")
            subtitleLabel.stringValue = tr(plaqueIsLunch ? "Enjoy your meal, work can wait" : "Get up, stretch, look out the window")
        case .workShown:
            titleLabel.stringValue = tr("Back to work 💪")
            subtitleLabel.stringValue = tr("Break is over · closes by itself")
        case .hidden: break
        }
    }

    func setIcon(_ name: String, fallback: String, color: NSColor) {
        let img = NSImage(systemSymbolName: name, accessibilityDescription: nil)
            ?? NSImage(systemSymbolName: fallback, accessibilityDescription: nil)
        if let img { iconView.image = img.withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 22, weight: .regular)) }
        iconView.contentTintColor = color
    }

    // MARK: sound
    var soundEnabled: Bool {
        get { defaults.object(forKey: "soundEnabled") == nil ? true : defaults.bool(forKey: "soundEnabled") }
        set { defaults.set(newValue, forKey: "soundEnabled") }
    }
    /// Keys of events whose sound has already played, so it does not repeat when shown again (after "5 more minutes").
    var soundedBreakKey: Date?
    var soundedWorkKey: Date?
    var currentSound: NSSound?

    func playSound(_ name: String) {
        guard soundEnabled else { return }
        currentSound?.stop()
        let snd = NSSound(named: name) ?? NSSound(contentsOfFile: "/System/Library/Sounds/\(name).aiff", byReference: true)
        currentSound = snd
        snd?.play()
    }

    // MARK: auto-closing "Back to work"
    static let workAutoClose: TimeInterval = 15
    var workCloseAt: Date?
    var workCloseTimer: Timer?

    func cancelWorkAutoClose() {
        workCloseTimer?.invalidate(); workCloseTimer = nil
        workCloseAt = nil
    }

    func startWorkAutoClose() {
        cancelWorkAutoClose()
        let end = Date().addingTimeInterval(Self.workAutoClose)
        workCloseAt = end
        countdownLabel.stringValue = mmss(Self.workAutoClose)
        let t = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tickWorkAutoClose() }
        }
        RunLoop.main.add(t, forMode: .common)
        workCloseTimer = t
    }

    func tickWorkAutoClose() {
        guard let end = workCloseAt, plaqueState == .workShown else { cancelWorkAutoClose(); return }
        let left = end.timeIntervalSinceNow
        if left > 0 {
            let t = mmss(left)
            if countdownLabel.stringValue != t { countdownLabel.stringValue = t }
            return
        }
        cancelWorkAutoClose()
        closeAction()
    }

    func showBreakContent(remaining: TimeInterval, soundKey: Date? = nil, lunch: Bool = false) {
        cancelWorkAutoClose()
        plaqueIsLunch = lunch
        countdownLabel.textColor = .labelColor
        setIcon(lunch ? "fork.knife" : "cup.and.saucer.fill", fallback: "timer", color: .systemOrange)
        countdownLabel.isHidden = false
        countdownLabel.stringValue = mmss(remaining)
        snoozeButton.isHidden = false
        plaqueState = .breakShown
        applyTexts()
        plaque.show()
        // break start sound: once per break; without a key (demo), always
        if let k = soundKey {
            if soundedBreakKey != k { soundedBreakKey = k; playSound("Glass") }
        } else {
            playSound("Glass")
        }
    }

    func showWorkContent(silent: Bool = false, soundKey: Date? = nil) {
        setIcon("checkmark.circle.fill", fallback: "timer", color: .systemGreen)
        countdownLabel.isHidden = false
        countdownLabel.textColor = .secondaryLabelColor
        snoozeButton.isHidden = true
        plaqueState = .workShown
        applyTexts()
        plaque.show()
        startWorkAutoClose()
        if !silent {
            if let k = soundKey {
                if soundedWorkKey != k { soundedWorkKey = k; playSound("Glass") }
            } else {
                playSound("Glass")
            }
        }
    }

    // MARK: demo
    func tickDemo() {
        guard let end = demoEnd else { return }
        let left = end.timeIntervalSinceNow
        if left > 0 { countdownLabel.stringValue = mmss(left); return }
        demoEnd = nil
        timer?.invalidate(); timer = nil
        showWorkContent()   // closes itself after 15 s (in demo, quits the app)
    }

    // MARK: main logic
    func tick() {
        let now = Date()
        let cfg = config
        var statusText = ""
        var breakKey: Date? = nil
        var breakRemaining: TimeInterval = 0

        switch phase(at: now, config: cfg) {
        case .onBreak(let end):
            breakKey = end; breakRemaining = end.timeIntervalSince(now)
            statusText = mmss(breakRemaining)
            previewEnd = nil
        case .working(let nb):
            statusText = mmss(nb.timeIntervalSince(now))
        case .offHours(let nb):
            statusText = now < nb && Calendar.current.isDate(nb, inSameDayAs: now) ? mmss(nb.timeIntervalSince(now)) : ""
        case .lastHour:
            statusText = ""
        }
        let lunchEnd = lunchEndDate(at: now, config: cfg)
        if let le = lunchEnd {
            breakKey = le; breakRemaining = le.timeIntervalSince(now)
            statusText = mmss(breakRemaining)
            previewEnd = nil
        } else if let ls = lunchStartDate(at: now, config: cfg) {
            statusText = mmss(ls.timeIntervalSince(now))
        }
        if breakKey == nil, let pe = previewEnd {
            if now < pe { breakKey = pe; breakRemaining = pe.timeIntervalSince(now); statusText = mmss(breakRemaining) }
            else { previewEnd = nil }
        }
        let dayOff = isDayOff(now, config: cfg)
        if dayOff {
            // day off: no breaks, plaques or sounds
            breakKey = nil
            previewEnd = nil
            if plaqueState == .breakShown {
                plaqueState = .hidden
                plaque.hide()
            }
            trackedKey = nil
            closedKey = nil; snoozedKey = nil; snoozeUntil = nil
        }

        // paused during a break: take its plaque away
        if pausedToday && plaqueState == .breakShown { plaqueState = .hidden; plaque.hide() }

        if let key = breakKey {
            // a break is running
            if pausedToday {
                // show nothing
            } else {
                if trackedKey == nil { trackedKey = key }
                if plaqueState == .breakShown && plaqueIsLunch == (lunchEnd != nil) {
                    if !plaque.isVisible { plaque.show(animated: false) }
                    let t = mmss(breakRemaining)
                    if countdownLabel.stringValue != t { countdownLabel.stringValue = t }
                } else if closedKey == key {
                    // closed by hand: do not show it until the break ends
                } else if let su = snoozeUntil, snoozedKey == key, now < su {
                    // postponed for 5 minutes
                } else {
                    // also when "Back to work" is still up from the last break: change the content, no duplicates
                    showBreakContent(remaining: breakRemaining, soundKey: key, lunch: lunchEnd != nil)
                }
            }
        } else if let tk = trackedKey, now < tk, previewEnd == nil {
            // the mode or hours changed, so this is no longer a break, but its end has not come yet: not "Back to work"
            if plaqueState == .breakShown { countdownLabel.stringValue = mmss(tk.timeIntervalSince(now)) }
        } else if trackedKey != nil {
            // the break is over
            if !pausedToday {
                let wk = trackedKey
                // an open plaque changes its text; a closed or postponed one is shown again;
                // .workShown means it is already up, so do not duplicate it
                if plaqueState != .workShown { showWorkContent(soundKey: wk) }
            }
            trackedKey = nil
            closedKey = nil; snoozedKey = nil; snoozeUntil = nil
        }
        if pausedToday { statusText = tr("paused") }
        else if dayOff { statusText = tr("day off") }
        updateStatus(text: statusText)
        saveSession()
        // lunch is long: with its plaque closed, once a minute is enough
        scheduleNext(now: now, breakActive: breakKey != nil && lunchEnd == nil)
    }

    /// Once a second (aligned to the second), only during a break or while the break plaque is visible.
    /// Otherwise at the next minute boundary, but no later than the start of the next break.
    func scheduleNext(now: Date, breakActive: Bool) {
        timer?.invalidate()
        let ts = now.timeIntervalSince1970
        var delay: TimeInterval
        var tol: TimeInterval
        if breakActive || (plaqueState == .breakShown && plaque.isVisible) {
            delay = 1.0 - ts.truncatingRemainder(dividingBy: 1.0) + 0.01
            tol = 0.05
        } else {
            delay = 60.0 - ts.truncatingRemainder(dividingBy: 60.0) + 0.05
            tol = 0.5
        }
        var events: [Date] = []
        switch phase(at: now, config: config) {
        case .working(let nb): events.append(nb)
        case .offHours(let nb): events.append(nb)
        case .lastHour(let de, _): events.append(de)
        case .onBreak: break
        }
        if let ls = lunchStartDate(at: now, config: config) { events.append(ls) }
        if let su = snoozeUntil, su > now { events.append(su) }
        if let tk = trackedKey, tk > now { events.append(tk) }
        for e in events {
            let d = e.timeIntervalSince(now) + 0.02
            if d > 0 && d < delay { delay = d; tol = 0.05 }
        }
        let t = Timer(timeInterval: max(0.05, delay), repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        t.tolerance = tol
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    var lastStatus: String?
    func updateStatus(text: String) {
        let t = text.isEmpty ? "" : " " + text
        guard t != lastStatus else { return }
        lastStatus = t
        statusItem?.button?.title = t
    }

    func currentBreakKey(_ now: Date = Date()) -> Date? {
        if let e = currentRealBreakEnd(now) { return e }
        if let pe = previewEnd, now < pe { return pe }
        return nil
    }

    // MARK: plaque actions
    @objc func closeAction() {
        cancelWorkAutoClose()
        if demo { NSApp.terminate(nil); return }
        if plaqueState == .breakShown, let key = currentBreakKey() { closedKey = key }
        plaqueState = .hidden
        plaque.hide()
        saveSession()
    }

    @objc func snoozeAction() {
        if demo { return }
        guard plaqueState == .breakShown, let key = currentBreakKey() else { return }
        snoozedKey = key
        snoozeUntil = Date().addingTimeInterval(5 * 60)
        plaqueState = .hidden
        plaque.hide()
        saveSession()
        tick()
    }

    // MARK: menu
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let cfg = config
        let now = Date()
        let header: String
        if pausedToday { header = tr("Paused for today") }
        else if let le = lunchEndDate(at: now, config: cfg) { header = tr("Lunch ends in %@", mmss(le.timeIntervalSince(now))) }
        else if let ls = lunchStartDate(at: now, config: cfg) { header = tr("Lunch in %@", mmss(ls.timeIntervalSince(now))) }
        else {
            switch phase(at: now, config: cfg) {
            case .working(let nb): header = tr("Break in %@", mmss(nb.timeIntervalSince(now)))
            case .onBreak(let e): header = tr("On break, %@ left", mmss(e.timeIntervalSince(now)))
            case .lastHour(let de, _):
                let f = DateFormatter(); f.dateFormat = "HH:mm"
                header = tr("Day ends at %@ · no more breaks", f.string(from: de))
            case .offHours(let nb):
                let f = DateFormatter(); f.locale = L10n.locale
                f.dateFormat = Calendar.current.isDate(nb, inSameDayAs: now) ? "HH:mm" : "EEE HH:mm"
                let label = isDayOff(now, config: cfg) ? tr("Day off") : tr("Outside work hours")
                header = tr("%@ · break at %@", label, f.string(from: nb))
            }
        }
        let h = NSMenuItem(title: header, action: nil, keyEquivalent: "")
        h.isEnabled = false
        menu.addItem(h)
        menu.addItem(.separator())

        for m in [Mode.m5010, .m4515, .m4020] {
            let it = NSMenuItem(title: tr("Mode %@  (break at :%d, %d min)", m.title, m.breakMinute, m.breakLen), action: #selector(setMode(_:)), keyEquivalent: "")
            it.target = self
            it.representedObject = m.rawValue
            it.state = cfg.mode == m ? .on : .off
            menu.addItem(it)
        }

        let hours = NSMenuItem(title: tr("Work hours: %@", "\(cfg.startHour):00–\(cfg.endHour):00"), action: nil, keyEquivalent: "")
        let sub = NSMenu()
        let starts = NSMenuItem(title: tr("Start"), action: nil, keyEquivalent: "")
        let ssub = NSMenu()
        for s in 5...12 {
            let it = NSMenuItem(title: "\(s):00", action: #selector(setStart(_:)), keyEquivalent: "")
            it.target = self; it.tag = s; it.state = cfg.startHour == s ? .on : .off
            it.isEnabled = s < cfg.endHour
            ssub.addItem(it)
        }
        starts.submenu = ssub
        let ends = NSMenuItem(title: tr("End"), action: nil, keyEquivalent: "")
        let esub = NSMenu()
        for e in 13...23 {
            let it = NSMenuItem(title: "\(e):00", action: #selector(setEnd(_:)), keyEquivalent: "")
            it.target = self; it.tag = e; it.state = cfg.endHour == e ? .on : .off
            it.isEnabled = e > cfg.startHour
            esub.addItem(it)
        }
        ends.submenu = esub
        sub.addItem(starts); sub.addItem(ends)
        hours.submenu = sub
        menu.addItem(hours)

        let lunch = NSMenuItem(title: cfg.lunchEnabled ? tr("Lunch: %@", "\(hhmm(cfg.lunchStart))–\(hhmm(cfg.lunchEnd))") : tr("Lunch: off"), action: nil, keyEquivalent: "")
        let lsub = NSMenu()
        let lon = NSMenuItem(title: tr("Take lunch into account"), action: #selector(toggleLunch), keyEquivalent: "")
        lon.target = self; lon.state = cfg.lunchEnabled ? .on : .off
        lsub.addItem(lon)
        lsub.addItem(.separator())
        let lstarts = NSMenuItem(title: tr("Start"), action: nil, keyEquivalent: "")
        let lssub = NSMenu()
        for t in stride(from: 11 * 60, through: 16 * 60, by: 30) {
            let it = NSMenuItem(title: hhmm(t), action: #selector(setLunchStart(_:)), keyEquivalent: "")
            it.target = self; it.tag = t; it.state = cfg.lunchStart == t ? .on : .off
            it.isEnabled = t < cfg.lunchEnd
            lssub.addItem(it)
        }
        lstarts.submenu = lssub
        let lends = NSMenuItem(title: tr("End"), action: nil, keyEquivalent: "")
        let lesub = NSMenu()
        for t in stride(from: 11 * 60 + 30, through: 17 * 60, by: 30) {
            let it = NSMenuItem(title: hhmm(t), action: #selector(setLunchEnd(_:)), keyEquivalent: "")
            it.target = self; it.tag = t; it.state = cfg.lunchEnd == t ? .on : .off
            it.isEnabled = t > cfg.lunchStart
            lesub.addItem(it)
        }
        lends.submenu = lesub
        lsub.addItem(lstarts); lsub.addItem(lends)
        lunch.submenu = lsub
        menu.addItem(lunch)
        menu.addItem(.separator())

        let show = NSMenuItem(title: tr("Show break now"), action: #selector(preview), keyEquivalent: "")
        show.target = self
        menu.addItem(show)

        let pause = NSMenuItem(title: tr("Pause for today"), action: #selector(togglePause), keyEquivalent: "")
        pause.target = self
        pause.state = pausedToday ? .on : .off
        menu.addItem(pause)

        let snd = NSMenuItem(title: tr("Sound"), action: #selector(toggleSound), keyEquivalent: "")
        snd.target = self
        snd.state = soundEnabled ? .on : .off
        menu.addItem(snd)

        let wknd = NSMenuItem(title: tr("Work on weekends"), action: #selector(toggleWeekends), keyEquivalent: "")
        wknd.target = self
        wknd.state = cfg.workWeekends ? .on : .off
        menu.addItem(wknd)

        let lang = NSMenuItem(title: tr("Language"), action: nil, keyEquivalent: "")
        let langSub = NSMenu()
        for c in [nil] + L10n.available.map(Optional.some) {
            let it = NSMenuItem(title: c.map(L10n.name) ?? tr("System default"), action: #selector(setLanguage(_:)), keyEquivalent: "")
            it.target = self
            it.representedObject = c
            it.state = L10n.code == c ? .on : .off
            langSub.addItem(it)
            if c == nil { langSub.addItem(.separator()) }
        }
        lang.submenu = langSub
        menu.addItem(lang)

        let login = NSMenuItem(title: tr("Launch at login"), action: #selector(toggleLogin), keyEquivalent: "")
        login.target = self
        let st = SMAppService.mainApp.status
        login.state = st == .enabled ? .on : .off
        if st == .requiresApproval { login.title = tr("Launch at login (approve in System Settings)") }
        menu.addItem(login)
        menu.addItem(.separator())
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let releases = NSMenuItem(title: tr("Version %@ · check for updates", version), action: #selector(openReleases), keyEquivalent: "")
        releases.target = self
        menu.addItem(releases)
        menu.addItem(NSMenuItem(title: tr("Quit"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
    }

    @objc func setMode(_ sender: NSMenuItem) {
        guard let r = sender.representedObject as? String, let m = Mode(rawValue: r) else { return }
        var c = config; c.mode = m; config = c
        tick()
    }
    @objc func setStart(_ s: NSMenuItem) { var c = config; c.startHour = s.tag; config = c; tick() }
    @objc func setEnd(_ s: NSMenuItem) { var c = config; c.endHour = s.tag; config = c; tick() }
    @objc func toggleLunch() { var c = config; c.lunchEnabled.toggle(); config = c; tick() }
    @objc func setLunchStart(_ s: NSMenuItem) { var c = config; c.lunchStart = s.tag; config = c; tick() }
    @objc func setLunchEnd(_ s: NSMenuItem) { var c = config; c.lunchEnd = s.tag; config = c; tick() }
    @objc func togglePause() { pausedToday.toggle(); tick() }
    @objc func setLanguage(_ s: NSMenuItem) {
        L10n.select(s.representedObject as? String)
        defaults.set(L10n.code, forKey: "language")
        applyTexts()
        tick()
    }
    @objc func toggleSound() { soundEnabled.toggle() }
    @objc func toggleWeekends() { var c = config; c.workWeekends.toggle(); config = c; tick() }
    @objc func preview() {
        if isDayOff(Date(), config: config) { return }
        if pausedToday { pausedToday = false }
        if currentBreakKey() != nil {
            closedKey = nil; snoozeUntil = nil; snoozedKey = nil
        } else {
            previewEnd = Date().addingTimeInterval(TimeInterval(config.mode.breakLen * 60))
            closedKey = nil; snoozeUntil = nil
        }
        if plaqueState == .workShown { cancelWorkAutoClose(); plaqueState = .hidden; plaque.panel.orderOut(nil) }
        tick()
    }
    /// The app itself never goes online: the browser shows the latest release.
    @objc func openReleases() {
        NSWorkspace.shared.open(URL(string: "https://github.com/skrasilnikoff/itscuptime/releases/latest")!)
    }
    @objc func toggleLogin() {
        do {
            if SMAppService.mainApp.status == .enabled { try SMAppService.mainApp.unregister() }
            else { try SMAppService.mainApp.register() }
        } catch { NSLog("itscuptime login item: \(error)") }
    }
}

let args = CommandLine.arguments
if args.contains("--selftest") { exit(runSelfTest()) }
// --login on|off: turn launch at login on or off without opening the menu
if let i = args.firstIndex(of: "--login"), i + 1 < args.count {
    do {
        if args[i + 1] == "off" { try SMAppService.mainApp.unregister() } else { try SMAppService.mainApp.register() }
    } catch { print("login item: \(error.localizedDescription)") }
    print("login item status: \(SMAppService.mainApp.status.rawValue)")   // 1 = enabled, 2 = needs approval
    exit(0)
}
let demoMode = args.contains("--demo")

MainActor.assumeIsolated {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let delegate = AppDelegate(demo: demoMode)
    app.delegate = delegate
    objc_setAssociatedObject(app, "itscuptimeDelegate", delegate, .OBJC_ASSOCIATION_RETAIN)
    app.run()
}
