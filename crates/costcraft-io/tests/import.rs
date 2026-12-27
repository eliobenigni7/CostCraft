//! Imports read what a file says, ask about what it does not, and refuse the rest.

use std::fs;

use costcraft_core::*;
use costcraft_io::{Error, *};
use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn source(name: &str, bytes: impl AsRef<[u8]>) -> SourceFile {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    fs::write(&path, bytes).unwrap();
    read_source(&path).unwrap()
}

fn starter() -> Document {
    Document::new(starter_model("Test", "EUR"))
}

/// Inspects a ledger and imports it as proposed.
fn bring(
    document: &Document,
    file: &SourceFile,
    options: &ImportOptions,
) -> Result<Imported, Error> {
    let seen = inspect(file, Guess::Ledger, &document.state().model, None)?;
    let profile = ImportProfile {
        id: "gl".into(),
        format: seen.format,
        content: seen.content,
    };
    import(
        document.state(),
        file,
        &profile,
        "actuals",
        options,
        "me",
        "now",
    )
}

fn accept(document: &mut Document, imported: Imported) {
    document
        .apply(imported.commands, "me", "now", None)
        .unwrap();
}

fn refusal(result: Result<Imported, Error>) -> String {
    match result.unwrap_err() {
        Error::Import(message) => message,
        other => panic!("{other:?}"),
    }
}

fn unreadable(result: Result<Imported, Error>) -> Vec<u32> {
    match result.unwrap_err() {
        Error::Unreadable(rows) => rows.iter().map(|r| r.row).collect(),
        other => panic!("{other:?}"),
    }
}

const PLAIN: &str = "Date,Amount,Currency,Vendor,Account\n\
    2026-03-05,1200.50,EUR,Acme,6010\n\
    2026-03-06,-200.50,EUR,Acme,6010\n\
    2026-04-01,99.123,EUR,Beta,6020\n";

#[test]
fn sample_sources_import_into_the_sample() {
    let folder = tempfile::tempdir().unwrap();
    let names = write_sample_sources(folder.path()).unwrap();
    let mut document = sample_document(300);
    let state = document.state().clone();
    let file = |at: usize| read_source(&folder.path().join(&names[at])).unwrap();

    for (at, guess) in [(0, Guess::Ledger), (1, Guess::Metrics)] {
        let profile = &state.model.import_profiles[at];
        let seen = inspect(&file(at), guess, &state.model, None).unwrap();
        assert_eq!(seen.questions, Vec::<String>::new());
        assert_eq!(
            (&seen.format, &seen.content),
            (&profile.format, &profile.content)
        );
        let imported = import(
            &state,
            &file(at),
            profile,
            "actuals",
            &ImportOptions::default(),
            "me",
            "now",
        )
        .unwrap();
        assert_eq!(imported.rounded, 0);
        accept(&mut document, imported);
    }
    assert_eq!(import_objects(&state.model, &file(2)).unwrap().len(), 60);
    let same = import_objects(&state.model, &file(2)).unwrap();
    document.apply(same, "me", "now", None).unwrap();
    assert_eq!(document.state().model, state.model);

    let key = RunKey {
        version: "actuals".into(),
        period: "2026-04".parse().unwrap(),
        scenario: None,
    };
    let run = run(document.state(), &key).unwrap();
    assert_eq!(run.check(), Vec::<String>::new());
    let stopped: Decimal = run.unallocated.iter().map(|u| u.amount).sum();
    assert!(stopped.to_f64() / run.ledger_total.to_f64() < 0.06);
}

#[test]
fn an_italian_file_reads_without_questions() {
    let text = "Estratto contabile;;;;;\n\nData registrazione;Dare;Avere;Divisa;Fornitore;Centro di costo;Causale\n\
        31/03/2026;1.234,50;;eur;Società Àncora;CC1;Attività è \"in corso\"\n\
        01/04/2026;;34,5;EUR;Rossi;CC2;Nota\n";
    let (bytes, ..) = encoding_rs::WINDOWS_1252.encode(text);
    let file = source("a.csv", &bytes);
    let mut document = starter();
    let seen = inspect(&file, Guess::Ledger, &document.state().model, None).unwrap();
    assert_eq!(seen.questions, Vec::<String>::new());
    assert_eq!(seen.format.encoding, Encoding::Windows1252);
    assert_eq!(seen.format.delimiter, ';');
    assert_eq!(seen.format.decimal_mark, DecimalMark::Comma);
    assert_eq!(seen.format.dates, DateOrder::DayFirst);
    assert_eq!(seen.format.skip_rows, 2);
    assert_eq!(seen.sample.len(), 2);

    let imported = bring(&document, &file, &ImportOptions::default()).unwrap();
    assert_eq!(imported.periods.len(), 2);
    accept(&mut document, imported);
    let [march, april] = &document.state().batches[..] else {
        panic!()
    };
    assert_eq!(march.lines.rows, [4]);
    assert_eq!(march.lines.amounts, [d("1234.5")]);
    assert_eq!(march.lines.currencies.get(0), "EUR");
    assert_eq!(march.lines.dimension("vendor", 0), "Società Àncora");
    assert_eq!(
        march.lines.dimension("description", 0),
        "Attività è \"in corso\""
    );
    assert_eq!(april.lines.amounts, [d("-34.5")]);
    assert_eq!(april.lines.rows, [5]);
}

#[test]
fn what_a_file_does_not_settle_becomes_a_question() {
    let model = starter_model("Test", "EUR");
    let ask = |text: &str| {
        let file = source("a.csv", text);
        let seen = inspect(&file, Guess::Ledger, &model, None).unwrap();
        let answered = inspect(&file, Guess::Ledger, &model, Some(&seen.format)).unwrap();
        assert_eq!(answered.content, seen.content);
        assert_eq!(answered.questions, Vec::<String>::new());
        seen.questions
    };
    let both = ask("Date;Amount;Currency\n03/04/2026;1.234;EUR\n05/05/2026;12;EUR\n");
    assert!(
        both[0].contains("1.234") && both[1].contains("03/04/2026"),
        "{both:?}"
    );
    // One value that can only be read one way settles it.
    assert!(ask("Date;Amount;Currency\n13/04/2026;1.234;EUR\n03/04/2026;1,5;EUR\n").is_empty());
    assert!(ask("Date,Amount,Currency\n04/13/2026,\"1,234\",EUR\n03/04/2026,1.5,EUR\n").is_empty());

    let file = source("a.csv", "Name,Reference\nx,y\n");
    let seen = inspect(&file, Guess::Ledger, &model, None).unwrap();
    assert_eq!(seen.questions.len(), 3, "{:?}", seen.questions);
}

#[test]
fn a_file_enters_a_version_once_unless_it_replaces() {
    let mut document = starter();
    let file = source("a.csv", PLAIN);
    let imported = bring(&document, &file, &ImportOptions::default()).unwrap();
    assert_eq!(imported.rows, 3);
    assert_eq!(imported.totals["EUR"], d("1099.123"));
    assert!(matches!(
        imported.commands[0],
        Command::PutImportProfile { .. }
    ));
    accept(&mut document, imported);
    let id = &document.state().batches[0].id;
    assert_eq!(*id, format!("actuals/2026-03/gl/{}", &file.sha256[..12]));

    let again = bring(&document, &file, &ImportOptions::default());
    assert!(refusal(again).contains("already imported"));

    let replace = ImportOptions {
        replace: true,
        ..Default::default()
    };
    let march = source(
        "b.csv",
        "Date,Amount,Currency,Vendor,Account\n2026-03-31,5,EUR,Acme,6010\n",
    );
    let imported = bring(&document, &march, &replace).unwrap();
    assert_eq!(imported.commands.len(), 2, "remove March, add March");
    accept(&mut document, imported);
    let totals: Vec<Decimal> = document
        .state()
        .batches
        .iter()
        .map(|b| b.lines.amounts.iter().copied().sum())
        .collect();
    assert_eq!(totals, [d("99.123"), d("5")]);
    // The same file again, in place of itself.
    let imported = bring(&document, &march, &replace).unwrap();
    accept(&mut document, imported);
    assert_eq!(document.state().batches.len(), 2);
}

#[test]
fn the_control_total_must_match() {
    let document = starter();
    let with = |total: &str| ImportOptions {
        control_total: Some(d(total)),
        ..Default::default()
    };
    let file = source("a.csv", PLAIN);
    assert!(bring(&document, &file, &with("1099.123")).is_ok());
    let message = refusal(bring(&document, &file, &with("1100")));
    for figure in ["1099.123", "1100", "-0.877"] {
        assert!(message.contains(figure), "{message}");
    }
    let mixed = source("a.csv", PLAIN.replace("99.123,EUR", "99.123,USD"));
    assert!(refusal(bring(&document, &mixed, &with("1"))).contains("single currency"));
}

#[test]
fn unreadable_rows_stop_the_file_or_are_recorded() {
    let mut document = starter();
    let file = source(
        "a.csv",
        "Date,Amount,Currency\n\
         2026-04-01,5.25,EUR\n\
         \n\
         2026-04-02,abc,EUR\n\
         ,7,EUR\n\
         2026-05-01,7,\n\
         2026-04-03,,EUR\n\
         2026-04-03,1,EURO\n\
         2026-04-03,1,000,EUR\n\
         ,,\n\
         2026-04-04,2,usd\n",
    );
    let rows = [4, 5, 6, 7, 8, 9];
    assert_eq!(
        unreadable(bring(&document, &file, &ImportOptions::default())),
        rows
    );
    let skip = ImportOptions {
        skip_unreadable: true,
        ..Default::default()
    };
    let imported = bring(&document, &file, &skip).unwrap();
    assert_eq!((imported.rows, imported.rejected.len()), (2, 6));
    accept(&mut document, imported);
    let batch = &document.state().batches[0];
    assert_eq!(
        batch.rejected.iter().map(|r| r.row).collect::<Vec<_>>(),
        rows
    );
    assert_eq!(batch.lines.rows, [2, 11]);
}

#[test]
fn hostile_or_broken_files_are_refused_in_words() {
    let document = starter();
    let import = |bytes: Vec<u8>| {
        refusal(bring(
            &document,
            &source("a.csv", bytes),
            &ImportOptions::default(),
        ))
    };
    let with = |extra: &str| [PLAIN, extra].concat().into_bytes();
    assert!(
        import(with(
            "2026-03-01,1,EUR,\"24 inch,6010\n2026-03-01,1,EUR,x,6010\n"
        ))
        .contains("quotation")
    );
    let long = format!("2026-03-01,1,EUR,{},6010\n", "x".repeat(40_000));
    assert!(import(with(&long)).contains("32 KiB"));
    assert!(import(with(&",".repeat(500))).contains("400 columns"));
    assert!(import(b"a\0b".to_vec()).contains("neither"));
    assert!(import(b"\xff\xfeD\0a\0".to_vec()).contains("UTF-16"));
    assert!(import(vec![]).contains("empty"));
    assert!(import(b"Date,Amount,Currency\n".to_vec()).contains("no rows"));
    assert!(
        import(b"Date,Amount,Amount,Currency\n2026-03-01,1,2,EUR\n".to_vec())
            .contains("two columns")
    );
    let bad = source("a.xlsx", b"PK\x03\x04 and nothing else");
    assert!(matches!(
        inspect(&bad, Guess::Ledger, &document.state().model, None),
        Err(Error::Format(_))
    ));
}

#[test]
fn closed_periods_and_missing_columns_are_named() {
    let mut document = starter();
    let file = source("a.csv", PLAIN);
    let close = Command::ClosePeriod {
        version: "actuals".into(),
        period: "2026-04".parse().unwrap(),
    };
    document.apply(vec![close], "me", "now", None).unwrap();
    let message = refusal(bring(&document, &file, &ImportOptions::default()));
    assert!(message.contains("2026-04 is closed"), "{message}");

    let mut seen = inspect(&file, Guess::Ledger, &document.state().model, None).unwrap();
    if let ImportContent::Ledger { currency, .. } = &mut seen.content {
        *currency = Input::Column("Divisa".into());
    }
    let profile = ImportProfile {
        id: "gl".into(),
        format: seen.format,
        content: seen.content,
    };
    let options = ImportOptions::default();
    let result = import(
        document.state(),
        &file,
        &profile,
        "actuals",
        &options,
        "",
        "",
    );
    assert!(refusal(result).contains("\"Divisa\""));
}

#[test]
fn a_workbook_keeps_its_numbers_and_dates() {
    let mut book = Workbook::new();
    book.add_worksheet().set_name("Notes").unwrap();
    let sheet = book.add_worksheet().set_name("Ledger").unwrap();
    sheet.write(2, 1, "Date").unwrap();
    sheet.write(2, 2, "Amount").unwrap();
    sheet.write(2, 3, "Currency").unwrap();
    sheet.write(2, 4, "Account").unwrap();
    let date = Format::new().set_num_format("dd/mm/yyyy");
    let day = ExcelDateTime::from_ymd(2026, 4, 3).unwrap();
    for (row, amount) in [(3, 0.1), (4, 1234.56), (6, -1e-7)] {
        sheet.write_with_format(row, 1, &day, &date).unwrap();
        sheet.write(row, 2, amount).unwrap();
        sheet.write(row, 3, "EUR").unwrap();
        sheet.write(row, 4, 6010).unwrap();
    }
    let mut document = starter();
    // Recognised by what it holds, not by its name.
    let file = source("ledger.csv", book.save_to_buffer().unwrap());
    let model = &document.state().model;
    let seen = inspect(&file, Guess::Ledger, model, None).unwrap();
    assert_eq!(seen.sheets, ["Notes", "Ledger"]);
    assert_eq!(seen.format.sheet.as_deref(), Some("Ledger"));
    assert_eq!(
        seen.questions.len(),
        1,
        "only which sheet: {:?}",
        seen.questions
    );
    let profile = ImportProfile {
        id: "gl".into(),
        format: seen.format,
        content: seen.content,
    };
    let options = ImportOptions::default();
    let imported = import(
        document.state(),
        &file,
        &profile,
        "actuals",
        &options,
        "",
        "",
    )
    .unwrap();
    assert_eq!(imported.rounded, 0);
    accept(&mut document, imported);
    let batch = &document.state().batches[0];
    assert_eq!(batch.period.to_string(), "2026-04");
    assert_eq!(batch.lines.rows, [4, 5, 7]);
    assert_eq!(
        batch.lines.amounts,
        [d("0.1"), d("1234.56"), d("-0.0000001")]
    );
    assert_eq!(batch.lines.dimension("account", 0), "6010");
}

fn with_objects() -> Document {
    let mut document = starter();
    let file = source(
        "objects.csv",
        "id,name,tier,parent,pass_through,aliases,site\n\
         A1,CRM,Applications,G,no,Customers| crm2,Milan\n\
         G,Group,applications,,,,\n\
         A2,Shop,applications,G,FALSE,,\n\
         R,Rent,applications,,1,,\n\
         T1,Teams,towers,,,,\n\
         T2,shop,towers,,,,\n",
    );
    let commands = import_objects(&document.state().model, &file).unwrap();
    document.apply(commands, "me", "now", None).unwrap();
    document
}

#[test]
fn objects_and_taxonomies_come_from_plain_files() {
    let document = with_objects();
    let model = &document.state().model;
    let crm = &model.objects["A1"];
    assert_eq!(crm.aliases, ["Customers", "crm2"]);
    assert_eq!(
        (crm.tier.as_str(), crm.parent.as_deref()),
        ("applications", Some("G"))
    );
    assert_eq!(crm.dimensions["site"], "Milan");
    assert!(model.objects["R"].pass_through);

    let bad = source(
        "o.csv",
        "id,name,tier,pass_through\nX,,towers,\nY,y,moon,\nZ,z,towers,maybe\nZ,z,towers,\n",
    );
    match import_objects(model, &bad).unwrap_err() {
        Error::Unreadable(rows) => assert_eq!(rows.len(), 4, "{rows:?}"),
        other => panic!("{other:?}"),
    }
    let typo = source("o.csv", "id,name,tier,sitee\nX,x,towers,Milan\n");
    assert!(matches!(import_objects(model, &typo), Err(Error::Import(m)) if m.contains("sitee")));

    let file = source("t.csv", "id,name,parent\nb,Below,a\na,Above,\n");
    let mut document = document;
    let command = import_taxonomy(&file, "mine", "Mine", "2").unwrap();
    document.apply(vec![command], "me", "now", None).unwrap();
}

#[test]
fn metric_values_find_their_objects_or_are_refused() {
    let mut document = with_objects();
    let bring = |document: &Document, text: &str, options: &ImportOptions| {
        let file = source("m.csv", text);
        let seen = inspect(&file, Guess::Metrics, &document.state().model, None).unwrap();
        let profile = ImportProfile {
            id: "drivers".into(),
            format: seen.format,
            content: seen.content,
        };
        import(
            document.state(),
            &file,
            &profile,
            "actuals",
            options,
            "me",
            "now",
        )
    };
    let options = ImportOptions::default();
    let header = "Metric,Period,Object,To,Value\n";
    let good = format!(
        "{header}Users,2026-03,customers,,300\nusers,2026-03,A2,,\nhours,2026-03,teams,CRM,12.5\n"
    );
    let imported = bring(&document, &good, &options).unwrap();
    assert_eq!(imported.rows, 3);
    assert_eq!(imported.totals["users"], d("300"));
    accept(&mut document, imported);
    let key = |metric: &str| MetricKey {
        metric: metric.into(),
        version: "actuals".into(),
        period: "2026-03".parse().unwrap(),
    };
    let users = &document.state().metrics[&key("users")];
    assert_eq!(users.len(), 1, "a blank value is unknown, not zero");
    assert_eq!(
        document.state().metrics[&key("hours")][&("T1".into(), Some("A1".into()))],
        d("12.5")
    );

    let bad = format!(
        "{header}users,2026-03,shop,,1\nusers,2026-03,nobody,,1\nusers,2026-03,A1,,1\nusers,2026-03,crm,,1\n\
         users,2026-03,G,,1\nusers,2026-03,A2,T1,1\nhours,2026-03,T1,,1\nspeed,2026-03,A1,,1\n"
    );
    assert_eq!(
        unreadable(bring(&document, &bad, &options)),
        [2, 3, 5, 6, 7, 8, 9]
    );
}

fn questions(text: &str) -> Vec<String> {
    let model = starter_model("Test", "EUR");
    let file = source("a.csv", text);
    let seen = inspect(&file, Guess::Ledger, &model, None).unwrap();
    seen.questions
}

fn reasons(document: &Document, text: &str) -> Vec<String> {
    let file = source("a.csv", text);
    match bring(document, &file, &ImportOptions::default()) {
        Ok(_) => vec![],
        Err(Error::Unreadable(rows)) => rows.into_iter().map(|r| r.reason).collect(),
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn whole_numbers_do_not_settle_the_decimal_mark() {
    let whole = "Date,Amount,Currency\n2026-01-31,900,EUR\n2026-01-31,15,EUR\n";
    let asked = questions(whole);
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("decimal mark"), "{asked:?}");
    // The only evidence can be in the last of many rows.
    let mut long = String::from("Date,Amount,Currency\n");
    long += &"01/02/2026,1,EUR\n".repeat(100_001);
    let asked = questions(&format!("{long}01/02/2026,1.234,EUR\n"));
    assert!(asked[0].contains("1.234"), "{asked:?}");
    assert!(asked[1].contains("01/02/2026"), "{asked:?}");
    let settled = questions(&format!("{long}13/02/2026,1.5,EUR\n"));
    assert_eq!(settled, Vec::<String>::new());
    // A day equal to the month tells nothing either.
    assert_eq!(
        questions("Date,Amount,Currency\n01/01/2026,1.5,EUR\n").len(),
        1
    );
}

#[test]
fn a_period_stored_as_a_number_with_decimals_is_refused() {
    let document = starter();
    let bring = |period: f64| {
        let mut book = Workbook::new();
        let sheet = book.add_worksheet();
        for (column, name) in (0u16..).zip(["Period", "Amount", "Currency"]) {
            sheet.write(0, column, name).unwrap();
        }
        sheet.write(1, 0, period).unwrap();
        sheet.write(1, 1, 5).unwrap();
        sheet.write(1, 2, "EUR").unwrap();
        let file = source("a.xlsx", book.save_to_buffer().unwrap());
        bring_all(&document, &file)
    };
    assert_eq!(bring(202610.0).unwrap().periods[0].to_string(), "2026-10");
    for period in [2026.1, 2026.09] {
        match bring(period).unwrap_err() {
            Error::Unreadable(rows) => assert!(rows[0].reason.contains("as text"), "{rows:?}"),
            other => panic!("{other:?}"),
        }
    }
    let rows = "Date,Amount,Currency\n2026.1,5.5,EUR\n2026.10,5.5,EUR\n";
    assert_eq!(reasons(&document, rows).len(), 1);
}

fn bring_all(document: &Document, file: &SourceFile) -> Result<Imported, Error> {
    bring(document, file, &ImportOptions::default())
}

#[test]
fn a_row_wider_than_the_header_is_unreadable_unless_all_are() {
    let document = starter();
    // An amount of 1234,56 split in two, with a blank note at the end.
    let split = "Date,Vendor,Amount,Currency,Note\n\
        2026-03-01,A,1234,EUR,x\n2026-03-01,A,1234,56,EUR,\n2026-03-01,B,5.5,EUR,x,\n";
    assert_eq!(reasons(&document, split).len(), 2);
    let closed = "Date;Amount;Currency\n2026-03-01;5,5;EUR;\n2026-03-02;6;EUR;\n";
    let file = source("a.csv", closed);
    assert_eq!(
        bring_all(&document, &file).unwrap().totals["EUR"],
        d("11.5")
    );
    let asked = questions(closed);
    assert!(asked.len() == 1 && asked[0].contains("1 more"), "{asked:?}");
}

#[test]
fn a_symbol_of_another_currency_is_unreadable() {
    let document = starter();
    let rows = |rows: &str| reasons(&document, &format!("Date,Amount,Currency\n{rows}"));
    let good = "2026-03-01,€ 5.5,EUR\n2026-03-01,£5,GBP\n2026-03-01,$5,USD\n2026-03-01,5 $,cad\n";
    assert_eq!(rows(good), Vec::<String>::new());
    let bad = "2026-03-01,€5.5,USD\n2026-03-01,£5,EUR\n2026-03-01,$5,EUR\n2026-03-01,$5,GBP\n\
        2026-03-01,$5,CHF\n";
    let found = rows(bad);
    assert_eq!(found.len(), 5);
    assert_eq!(found[1], "the amount is \"£5\" and the currency EUR");
    let credit = "Date,Debit,Credit,Currency\n2026-03-01,,$5.5,EUR\n";
    assert_eq!(reasons(&document, credit).len(), 1);
}

#[test]
fn negative_credits_are_asked_about_and_the_difference_has_a_limit() {
    let document = starter();
    let header = "Date,Debit,Credit,Currency\n2026-03-01,5.5,,EUR\n";
    assert_eq!(questions(header), Vec::<String>::new());
    let asked = questions(&format!("{header}2026-03-01,,-100,EUR\n"));
    assert!(
        asked.len() == 1 && asked[0].contains("-100 in row 3"),
        "{asked:?}"
    );
    let limit = "1000000000000000";
    let edge = format!("{header}2026-03-01,{limit},0,EUR\n");
    assert_eq!(reasons(&document, &edge), Vec::<String>::new());
    let over = reasons(&document, &format!("{header}2026-03-01,{limit},-1,EUR\n"));
    assert!(over.len() == 1 && over[0].contains("too large"), "{over:?}");
}

#[test]
fn a_lone_carriage_return_ends_a_line() {
    let mut document = starter();
    for (text, rows) in [
        (
            "Date,Amount,Currency\r2026-03-01,1.5,EUR\n2026-03-02,2,EUR\n",
            [2, 3],
        ),
        (
            "Date,Amount,Currency\r2026-03-01,2.5,EUR\r2026-03-02,2,EUR\r",
            [2, 3],
        ),
        (
            "Title\r\r\nDate,Amount,Currency\r\n2026-03-01,3.5,EUR\r\n\r\n2026-03-02,2,EUR",
            [4, 6],
        ),
    ] {
        let imported = bring_all(&document, &source("a.csv", text)).unwrap();
        accept(&mut document, imported);
        let batch = document.state().batches.last().unwrap();
        assert_eq!(batch.lines.rows, rows, "{text:?}");
    }
}

#[test]
fn a_sheet_with_cells_far_apart_is_refused_before_it_is_built() {
    let document = starter();
    for (row, column, words) in [(1, 16_383, "columns"), (1_048_575, 300, "too many")] {
        let mut book = Workbook::new();
        let sheet = book.add_worksheet();
        sheet.write(0, 0, "Date").unwrap();
        sheet.write(row, column, 1).unwrap();
        let file = source("a.xlsx", book.save_to_buffer().unwrap());
        match bring_all(&document, &file).unwrap_err() {
            Error::Format(m) => assert!(m.contains(words) && m.contains("span"), "{m}"),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_sheet_that_is_not_from_excel_is_refused_with_advice() {
    // Any ZIP that is neither kind of Excel workbook, an OpenDocument sheet included.
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("mimetype", options).unwrap();
    std::io::Write::write_all(&mut zip, b"application/vnd.oasis.opendocument.spreadsheet").unwrap();
    let file = source("ledger.ods", zip.finish().unwrap().into_inner());
    let refused = inspect(&file, Guess::Ledger, &starter_model("Test", "EUR"), None);
    let refused = refused.err().unwrap().to_string();
    assert!(refused.contains(".xlsx"), "{refused}");
}
