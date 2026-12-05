//! 真的去 OP.GG、MetaTFT 抓一次、整理，看格式有沒有變。要網路，所以預設不跑：
//! `ARGUS_OUT=<資料夾> cargo test --test tft_live -- --ignored --nocapture`

#[tokio::test]
#[ignore]
async fn fetch_and_compact() {
    let dir = std::env::var("ARGUS_OUT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join("argus-tft"));
    let v = argus_lib::tft::load(&dir, true).await.unwrap();
    let comps = v["comps"].as_array().unwrap();
    println!("賽季 {} {}、套路 {}、散件 {}、存在 {}", v["set"], v["patch"], comps.len(), v["components"].as_array().unwrap().len(), dir.display());
    assert_eq!(v["components"].as_array().unwrap().len(), 10);
    let id = comps[0]["id"].as_str().unwrap();
    let d = argus_lib::tft::detail(&dir, id, true).await.unwrap();
    println!("{}：站位 {}、變化 {}、視情況 {}、裝備優先度 {}、營運 {}", comps[0]["name"],
        d["positioning"]["units"].as_array().unwrap().len(), d["variants"].as_array().unwrap().len(),
        d["situational"].as_array().unwrap().len(), d["itemPriority"].as_array().unwrap().len(), d["timeline"].as_array().unwrap().len());
    assert!(!d["positioning"]["units"].as_array().unwrap().is_empty());
    let a = argus_lib::tft::augments(&dir, true).await.unwrap();
    let augs = a["augments"].as_object().unwrap();
    println!("海克斯 {}、有推薦的套路 {}、分級作者 {}", augs.len(), a["comps"].as_array().unwrap().len(), a["author"]);
    assert!(augs.len() > 100);
    assert!(augs.values().all(|x| x["name"].is_string()));
}
