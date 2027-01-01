//! Cascade-semantic diagnostics with production bootstrap and real QuickJS; process budgets, HWNDs, and pixels are verified separately.
use super::document_model_tests::collect;

#[test]
fn javascript_css_model_cascade_fonts_specificity_and_inline_reflection() {
    let fonts = collect(include_str!("../../tests/fixtures/javascript-fonts.js"));
    let root = &fonts["scene"];
    assert_eq!(
        root["style"]["fontFamily"],
        "\"MissingOtterFamily\",\"Consolas\",monospace"
    );
    assert_eq!(
        root["children"][0]["style"]["fontFamily"],
        root["style"]["fontFamily"]
    );
    assert_eq!(
        root["children"][1]["style"]["fontFamily"],
        "\"Segoe UI\",sans-serif"
    );

    let flex_border = collect(
        r#"NeuroSurface.define({mount({root}){
      const sheet=new CSSStyleSheet();sheet.replaceSync('*{box-sizing:border-box}:root{display:flex}div{border-style:solid}');
      document.adoptedStyleSheets=[sheet];root.innerHTML='<div><span>auto</span></div>';
    }});"#,
    );
    assert_eq!(
        flex_border["scene"]["children"][0]["layout"]["width"],
        "auto"
    );
    assert_eq!(
        flex_border["scene"]["children"][0]["style"]["borderWidth"],
        "3px"
    );

    let hidden = collect(
        r#"NeuroSurface.define({mount({root}){
      const sheet=new CSSStyleSheet();sheet.replaceSync(':root{display:flex;flex-direction:row;font-size:12px;line-height:18px}.hide{display:none}');
      document.adoptedStyleSheets=[sheet];root.className='hide';root.textContent='hidden';
    }});"#,
    );
    assert_eq!(hidden["scene"]["props"]["visible"], false);
    assert_eq!(
        hidden["scene"]["children"][0]["style"]["lineHeight"],
        "18px"
    );

    let author = collect(include_str!("../../tests/fixtures/javascript-css.js"));
    let root = &author["scene"];
    assert_eq!(root["type"], "row");
    assert_eq!(root["layout"]["gap"], "8px");
    for side in ["paddingTop", "paddingRight", "paddingBottom", "paddingLeft"] {
        assert_eq!(root["layout"][side], "4px");
    }
    assert_eq!(root["style"]["borderWidth"], "2px");
    assert_eq!(root["children"][0]["layout"]["width"], "32px");
    assert_eq!(root["children"][0]["style"]["background"], "#00ff00");
    assert_eq!(root["children"][0]["style"]["color"], "#ffffff");
    assert_eq!(root["children"][1]["style"]["textAlign"], "left");

    let specificity = collect(
        r#"NeuroSurface.define({mount({root}){
      root.innerHTML='<div class="a"><div class="a"><button class="x" disabled data-x="a,b">yes</button></div></div>';
      const a=new CSSStyleSheet(),b=new CSSStyleSheet();
      a.replaceSync('*{box-sizing:border-box} .a > .a .x{color:red} #surface-root button{color:blue} button:disabled{opacity:0.5} [data-x="a,b"]{background:red;background-color:green;background:blue}');
      b.replaceSync('/*first*/ #surface-root button:first-child{color:yellow} :root{font-weight:bold}');
      document.adoptedStyleSheets=[a,b];
    }});"#,
    );
    let button = &specificity["scene"]["children"][0]["children"][0]["children"][0];
    assert_eq!(button["style"]["color"], "yellow");
    assert_eq!(button["style"]["opacity"], 0.5);
    assert_eq!(button["style"]["background"], "blue");
    assert_eq!(button["style"]["fontWeight"], 700);

    let inline_removal = collect(
        r#"NeuroSurface.define({mount({root}){
      const sheet=new CSSStyleSheet();sheet.replaceSync(':root{background:red!important;color:green}');
      document.adoptedStyleSheets=[sheet];root.style.cssText='background:blue!important;color:red';
      if(root.style.getPropertyValue('background-color')!=='blue'||root.style.getPropertyPriority('background')!=='important')throw Error('reflection');
      if(root.style.removeProperty('background')!=='blue')throw Error('remove');root.style.color='';
      document.adoptedStyleSheets.push(new CSSStyleSheet());
    }});"#,
    );
    assert_eq!(inline_removal["scene"]["style"]["background"], "red");
    assert_eq!(inline_removal["scene"]["style"]["color"], "green");
}

#[test]
fn javascript_css_model_intrinsic_integrity_and_atomic_rejection() {
    let font_integrity = collect(include_str!(
        "../../tests/fixtures/javascript-fonts-integrity.js"
    ));
    assert_eq!(
        font_integrity["scene"]["style"]["fontFamily"],
        "\"MissingOtterFamily\",\"Microsoft YaHei\",monospace"
    );

    let css_integrity = collect(include_str!(
        "../../tests/fixtures/javascript-css-integrity.js"
    ));
    assert_eq!(css_integrity["scene"]["style"]["opacity"], 0.5);
    assert_eq!(css_integrity["scene"]["style"]["fontWeight"], 700);
    assert_eq!(css_integrity["scene"]["style"]["background"], "green");

    let rejected = collect(include_str!(
        "../../tests/fixtures/javascript-css-rejection.js"
    ));
    assert_eq!(rejected["scene"]["style"]["color"], "green");
    assert_eq!(rejected["scene"]["children"][0]["style"]["color"], "blue");
}
