const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { Window } = require("happy-dom");
const source = readFileSync(
  "crates/bridge-codex/src/quota-presentation.js",
  "utf8",
);
const tick = () => new Promise((resolve) => setTimeout(resolve, 20));
function attest(
  node,
  type = "plus_rate_limit_reached",
  actions = ["open_pricing_dialog", "reset_usage"],
) {
  node.__reactFiber$fixture = {
    memoizedProps: {},
    return: {
      memoizedProps: {
        banner: {
          banner_type: type,
          ctas: actions.map((action) => ({ action })),
        },
      },
    },
  };
}
(async () => {
  const w = new Window({ settings: { enableJavaScriptEvaluation: true } });
  const d = w.document;
  try {
    for (const labels of [
      ["Повысить тариф", "Сбросить лимит"],
      ["升级", "重置限制"],
      ["Mehr", "Zurücksetzen"],
      ["任意", "任意"],
    ]) {
      for (const action of ["reset_usage", "add_credits"]) {
        d.body.innerHTML =
          '<aside id="quota"><h3>Unrelated translated text</h3><div id="actions"><button>' +
          labels[0] +
          "</button><span><button>" +
          labels[1] +
          '</button></span></div></aside><aside id="billing"><div><button>Add credits</button><button>Upgrade</button></div></aside>';
        attest(d.querySelector("#quota"), "plus_rate_limit_reached", [
          "open_pricing_dialog",
          action,
        ]);
        w.eval(source);
        assert.equal(
          d
            .querySelector("#actions")
            .getAttribute("data-shtabium-native-quota-actions"),
          "owned",
        );
        assert.equal(
          d
            .querySelector("#billing")
            .querySelector("[data-shtabium-native-quota-actions]"),
          null,
        );
      }
    }
    // The recovery variant nests its action slot and title differently.
    d.body.innerHTML =
      '<aside class="banner-current"><div><h3>任意</h3><p>任意</p><div id="recovery"><button>任意</button><button>任意</button></div></div></aside>';
    attest(d.querySelector("aside"));
    w.eval(source);
    assert.equal(
      d
        .querySelector("#recovery")
        .getAttribute("data-shtabium-native-quota-actions"),
      "owned",
    );
    d.querySelector("aside").id = "quota";
    d.querySelector("#recovery").id = "actions";
    const banner = d.querySelector("#quota");
    const owned = d.createElement("div");
    owned.dataset.shtabiumQuotaRow = "owned";
    owned.innerHTML = "<button>Bridge</button>";
    d.querySelector("#actions").append(owned);
    await tick();
    assert.ok(d.querySelector("[data-shtabium-native-quota-actions]"));
    for (const type of [
      "image_generation_limit_reached",
      "selected_model_limit_reached",
      "luna_reserve",
      "unrecognized",
    ]) {
      attest(banner, type);
      banner.querySelector("h3").textContent = type;
      await tick();
      assert.equal(
        d.querySelector("[data-shtabium-native-quota-actions]"),
        null,
        type,
      );
    }
    attest(banner);
    banner.querySelector("h3").textContent = "恢复";
    await tick();
    const replacement = d.createElement("div");
    replacement.innerHTML = "<button>一</button><button>二</button>";
    d.querySelector("#actions").replaceWith(replacement);
    await tick();
    assert.equal(
      replacement.getAttribute("data-shtabium-native-quota-actions"),
      "owned",
    );
    // The native component's metadata never grants a match inside user message content.
    const message = d.createElement("article");
    message.dataset.messageId = "fixture";
    banner.replaceWith(message);
    message.append(banner);
    await tick();
    assert.equal(
      replacement.hasAttribute("data-shtabium-native-quota-actions"),
      false,
    );
    message.replaceWith(banner);
    await tick();
    assert.ok(replacement.hasAttribute("data-shtabium-native-quota-actions"));
    w.__shtabiumQuotaPresentation.dispose();
    assert.equal(
      d.querySelector(
        "[data-shtabium-native-quota-actions],[data-shtabium-native-quota-banner]",
      ),
      null,
    );
    replacement.append(d.createElement("button"));
    await tick();
    assert.equal(d.querySelector("[data-shtabium-native-quota-actions]"), null);
    console.log(
      "quota presentation: semantic variants, arbitrary translations, exclusions, replacement and cleanup passed",
    );
  } finally {
    w.__shtabiumQuotaPresentation?.dispose();
    w.happyDOM.abort();
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
