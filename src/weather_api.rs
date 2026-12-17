use serde_json::Value;
use std::time::Duration;

/// Shared temperature display for weather readouts and forecasts.
pub(crate) fn degrees(value: impl Into<f64>) -> String {
    let value = value.into();
    format!("{value:.0}°")
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherError {
    Network,
    Timeout,
    Service,
    InvalidData,
}

impl WeatherError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Network => "连接天气服务失败",
            Self::Timeout => "天气请求超时",
            Self::Service => "天气服务暂不可用",
            Self::InvalidData => "天气服务返回的数据不完整",
        }
    }
}

fn request_error(error: ureq::Error) -> WeatherError {
    match error {
        ureq::Error::Timeout(_) => WeatherError::Timeout,
        ureq::Error::StatusCode(_) => WeatherError::Service,
        _ => WeatherError::Network,
    }
}

pub(crate) fn get_json(url: &str) -> Result<Value, WeatherError> {
    let route = crate::general_services::network_route(url);
    let client = crate::mail::proxy::agent(route.as_ref(), Duration::from_secs(10));
    let mut response = client.get(url).call().map_err(request_error)?;
    response.body_mut().read_json().map_err(|error| match error {
        ureq::Error::Json(_) => WeatherError::InvalidData,
        other => request_error(other),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherPlace {
    pub code: Option<u32>,
    pub name: String,
    pub region: String,
    pub coords: String,
}

// Offline place names and parent relationships from ChinaGeoJson (MIT).
struct RegionIndex {
    places: std::collections::BTreeMap<u32, WeatherPlace>,
    children: std::collections::HashMap<u32, Vec<u32>>,
    aliases: std::collections::HashMap<String, Vec<u32>>,
}

fn short(name: &str) -> &str {
    ["特别行政区", "壮族自治区", "回族自治区", "维吾尔自治区", "自治区", "自治州", "地区", "省", "市", "区", "县"]
        .iter().find_map(|suffix| name.strip_suffix(suffix).filter(|s| s.chars().count() >= 2)).unwrap_or(name)
}

fn regions() -> &'static RegionIndex {
    static INDEX: std::sync::OnceLock<RegionIndex> = std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index = RegionIndex { places: Default::default(), children: Default::default(), aliases: Default::default() };
        let mut parents = std::collections::HashMap::new();
        for line in include_str!("../assets/weather/regions.tsv").lines() {
            let mut fields = line.split('\t');
            let code: u32 = fields.next().unwrap().parse().unwrap();
            let parent: u32 = fields.next().unwrap().parse().unwrap();
            let name = fields.next().unwrap();
            let coords = fields.next().unwrap();
            parents.insert(code, parent);
            index.children.entry(parent).or_default().push(code);
            index.places.insert(code, WeatherPlace { code: Some(code), name: name.into(), coords: coords.into(), region: String::new() });
        }
        for (&code, place) in &index.places {
            let mut keys = vec![place.name.clone(), short(&place.name).to_owned()];
            let mut parent = parents[&code];
            while let Some(ancestor) = index.places.get(&parent) {
                let mut extra = Vec::new();
                for key in &keys {
                    extra.push(format!("{}{key}", ancestor.name));
                    extra.push(format!("{}{key}", short(&ancestor.name)));
                }
                keys.extend(extra);
                parent = parents[&parent];
            }
            keys.sort();
            keys.dedup();
            for key in keys { index.aliases.entry(key).or_default().push(code); }
        }
        let labels: Vec<_> = index.places.keys().map(|&code| {
            let mut labels = Vec::new();
            let mut parent = parents[&code];
            while let Some(ancestor) = index.places.get(&parent) {
                labels.push(ancestor.name.as_str());
                parent = parents[&parent];
            }
            labels.push("中国");
            (code, labels.join("  /  "))
        }).collect();
        for (code, label) in labels { index.places.get_mut(&code).unwrap().region = label; }
        index
    })
}

pub(crate) fn subdivisions(code: u32) -> impl Iterator<Item=&'static WeatherPlace> {
    let index = regions();
    index.children.get(&code).into_iter().flatten().map(|id| &index.places[id])
}

pub(crate) fn search_places(input: &str) -> Result<Vec<WeatherPlace>, WeatherError> {
    let query = input.trim().replace('，', ",");
    let compact: String = query.chars().filter(|c| !c.is_whitespace() && *c != ',').collect();
    let index = regions();
    if let Some(ids) = index.aliases.get(compact.trim_start_matches("中国")) {
        let mut matches: Vec<_> = ids.iter().map(|id| index.places[id].clone()).collect();
        matches.sort_by_key(|p| !index.children.contains_key(&p.code.unwrap()));
        return Ok(matches);
    }
    let search = |query: &str| {
        let mut url = url::Url::parse("https://geocoding-api.open-meteo.com/v1/search").unwrap();
        url.query_pairs_mut().append_pair("name", query)
            .append_pair("count", "8").append_pair("language", "zh");
        parse_places(&get_json(url.as_str())?)
    };
    // Preserve city context when looking up districts with the same name.
    let parts = query.rsplit_once('市').or_else(|| query.split_once(' '));
    if let Some((city, district)) = parts {
        let city = city.rsplit('省').next().unwrap_or(city).trim();
        let district = district.trim();
        if !city.is_empty() && district.chars().count() >= 2 && district.ends_with(['区', '县']) {
            for term in [Some(district.to_string()), place_alias(district)].into_iter().flatten() {
                let hits: Vec<_> = search(&term)?.into_iter()
                    .filter(|p| p.region.contains(city) || p.name.contains(city)).collect();
                if !hits.is_empty() { return Ok(hits); }
            }
            return Ok(Vec::new());
        }
    }
    let places = search(&query)?;
    if places.is_empty() {
        if let Some(alias) = place_alias(&query) { return search(&alias); }
    }
    Ok(places)
}

fn place_alias(query: &str) -> Option<String> {
    let (name, qualifier) = query.split_once(',').unwrap_or((query, ""));
    let short = ["自治州", "市", "区", "县"].into_iter()
        .find_map(|suffix| name.trim().strip_suffix(suffix))
        .filter(|name| name.chars().count() >= 2)?;
    Some(if qualifier.is_empty() { short.into() } else { format!("{short},{qualifier}") })
}

fn parse_places(response: &Value) -> Result<Vec<WeatherPlace>, WeatherError> {
    if !response.is_object() || response["error"] == true {
        return Err(WeatherError::InvalidData);
    }
    let Some(results) = response.get("results") else { return Ok(Vec::new()); };
    let results = results.as_array().ok_or(WeatherError::InvalidData)?;
    let places = results.iter().filter_map(|value| {
        let name = value["name"].as_str()?.trim();
        let lat = value["latitude"].as_f64().filter(|n| (-90.0..=90.0).contains(n))?;
        let lon = value["longitude"].as_f64().filter(|n| (-180.0..=180.0).contains(n))?;
        if name.is_empty() { return None; }
        let mut regions = Vec::new();
        for key in ["admin3", "admin2", "admin1", "country"] {
            if let Some(region) = value[key].as_str().map(str::trim)
                .filter(|region| !region.is_empty() && *region != name && !regions.contains(region)) {
                regions.push(region);
            }
        }
        Some(WeatherPlace {
            code: None, name: name.into(),
            region: regions.join("  /  "),
            coords: format!("{lat},{lon}"),
        })
    }).collect();
    Ok(places)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn temperatures_share_rounding_and_the_degree_unit() {
        assert_eq!(degrees(-7), "-7°");
        assert_eq!(degrees(23.7_f32), "24°");
        assert_eq!(degrees(3.1_f32), "3°");
    }

    #[test]
    fn search_results_distinguish_namesakes_and_keep_coordinates() {
        let places = parse_places(&json!({"results": [
            {"name": "杭州", "admin2": "杭州", "admin1": "浙江", "country": "中国", "latitude": 30.3, "longitude": 120.1},
            {"name": "杭州", "admin1": "四川", "country": "中国", "latitude": 30.06, "longitude": 102.2},
            {"name": "损坏结果", "latitude": 150, "longitude": 102.2}
        ]})).unwrap();
        assert_eq!(places.len(), 2);
        assert_eq!(places[0].region, "浙江  /  中国");
        assert_eq!(places[0].coords, "30.3,120.1");
        assert_eq!(places[1].region, "四川  /  中国");
        assert!(parse_places(&json!({"generationtime_ms": 0.2})).unwrap().is_empty());
        assert_eq!(parse_places(&json!({"error": true})), Err(WeatherError::InvalidData));
    }

    #[test]
    fn chenggong_resolves_to_district_not_kunming_center() {
        for name in ["昆明呈贡区", "昆明市呈贡区", "呈贡", "云南省昆明市 呈贡区"] {
            let result = search_places(name).unwrap();
            assert_eq!(result[0].name, "呈贡区");
            assert_eq!(result[0].code, Some(530114));
        }
    }

    #[test]
    fn cities_expand_by_parent_code_and_keep_namesakes_separate() {
        for (query, child) in [("昆明","呈贡区"),("北京市","海淀区"),("广州","天河区"),("成都","武侯区"),("上海","浦东新区")] {
            let city = search_places(query).unwrap().remove(0);
            let part = subdivisions(city.code.unwrap()).find(|p| p.name == child).unwrap();
            assert_ne!(part.coords, city.coords);
            assert_eq!(&search_places(&format!("{query}{child}")).unwrap()[0], part);
        }
        assert!(search_places("鼓楼区").unwrap().len() >= 2);
        for (&parent, children) in &regions().children {
            if parent != 100000 { assert!(regions().places.contains_key(&parent)); }
            assert_eq!(subdivisions(parent).count(), children.len());
        }
    }

    #[test]
    fn chinese_city_and_district_suffixes_have_a_search_fallback() {
        assert_eq!(place_alias("海淀区").as_deref(), Some("海淀"));
        assert_eq!(place_alias("杭州市,浙江").as_deref(), Some("杭州,浙江"));
        assert_eq!(place_alias("北京市").as_deref(), Some("北京"));
        assert!(place_alias("浦东").is_none());
    }
}
