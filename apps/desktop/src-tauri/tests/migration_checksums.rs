//! Guard: a migration that has already shipped must never change again.
//!
//! sqlx records a SHA-384 of each migration file in `_sqlx_migrations` and
//! refuses to run when the file on disk no longer matches:
//!
//! ```text
//! migration failed: migration 1 was previously applied but has been modified
//! ```
//!
//! It has happened here. `0001_initial_schema.sql` has carried three different
//! checksums — commit `c49e337`, commit `faa3e2f`, and an uncommitted local
//! edit — and every difference was inside a SQL *comment*. Databases on disk
//! carry all three. Each change sent existing stores down the recovery path on
//! the next launch: backed up to `conduit.sqlite.corrupt-<unix>.bak`, replaced
//! by an empty one. No build error, no failing test, just the user's data gone.
//!
//! `repair_checksum_drift` now catches that case at runtime by comparing the
//! live schema against a freshly-migrated reference and re-stamping when they
//! agree, so a repeat is survivable. This test is the layer in front of it:
//! drift should not reach a user's machine in the first place, and the repair
//! cannot help someone whose SQL genuinely changed.
//!
//! It pins the checksum of every released migration, so a change fails here —
//! including a comment, a trailing newline, or a line ending.
//!
//! **When this fails, the fix is almost never to update the constant.** Revert
//! the edit and add a new numbered migration instead; forward-only is the whole
//! contract. Update a pinned value only for a migration that has never left
//! your machine, and then say so in the commit message.

use conduit_desktop::db::migrations::MIGRATOR;

/// `(version, sha-384 hex, description)` for every migration that has shipped.
/// Append a row when you add a migration; never edit an existing one.
const PINNED: &[(i64, &str, &str)] = &[
    (
        1,
        "da1f756a80b0573b9ccf1366424f39d18c04213b102716b5f663708d8f3dc3277b0584af86eaa2875c0889f70c91c083",
        "initial schema",
    ),
    (
        4,
        "881b465851f2a84e2e20650807ef727c13a068d29a99280e97de720842b06e5ffea922f2e21bc40a5b6272bd40958a53",
        "encryption key version",
    ),
    (
        5,
        "2cbc2e3108f28058184511b6d10425402c558de278000587584067dd93fb5fbd42c193780337d18b542883acfda38866",
        "artifacts single payload",
    ),
    (
        6,
        "346c657a9985d514e88400341732dffb79fe1f613c0736d2c22e64d819373b47b56b5c7ef049717e6d75c92368248408",
        "fts search",
    ),
    (
        7,
        "0ccf1995653e4031491890cfd49aac685e158bc237f2097ca8aa940a6eecadf00cca27a69a8daa4a0d2b52e594ac25cc",
        "prompts",
    ),
    (
        8,
        "c7489037ec6ab34702f4670f0604554af6550b64cb29a2aeabfbebaa0ef32e19a9159d89531fbd6a7f3f65e835f6194c",
        "usage",
    ),
    (
        9,
        "139ee988e9c6fa36a3521a90ddcd97cfcb9ba66c388730893cfb953b28d71df84dcad7da94d334587bb87e1fb1934986",
        "retry fork",
    ),
    (
        10,
        "f5134f6de540297df0738b86187f825370286c2f26ed1861e0913d692d28d64d9afa7b75324d89c086a60840bc1ab5aa",
        "workspace root",
    ),
    (
        11,
        "efd9d106e57d7a7121a5ab0e77645def9e304b16878467fac57b8c91c9098008534d31046b5e0fbcb17aa737c5a23660",
        "conversation chat settings",
    ),
    (
        12,
        "6bbb6f2dc887321b0e0875e6f8d1bd39bd287b0ea377d2c4cc0b1d3b11769572325d078691ff1b8b65166f7917b29483",
        "conversation organization",
    ),
    (
        13,
        "351870e76f9761798e784dc0386fa49062579948d1b2ed6c94e4945be3b73b076417f7c8f3686f2f3e43a8d6460f5eb5",
        "tool approval memory",
    ),
    (
        14,
        "d0c39d973bdf681dbe180c1b8dfb5ff664ae0a309922e044e477bcc82f5f337c980f87768f18a5525546afe32dfbb253",
        "conversation compactions",
    ),
    (
        15,
        "ec0c4098209366bace8541d5594f96915f0ff10323744ba8db29efaa691c964add2489144699a2a5a71f43324009bc6a",
        "conversation skills",
    ),
    (
        16,
        "3f9eb356b4da1fe546427fee65bbcc447f45856872bde2f531ae7d194ed5596bd8b5b0bc611119b2a3484921af0fd985",
        "memory items",
    ),
    (
        17,
        "65d0ae803d211d5ffbd6a3197e175a4dcbb4375902717f92f970617bb17260b8f8a81eba959600f2732a1ecc69434c98",
        "knowledge base",
    ),
    (
        18,
        "8d893510b065217f058ff65f6ed36a26352cf0ee8af04db9106dbd98e190a851863c70a5f97684f4c17d51966c0a30a1",
        "artifact network grants",
    ),
    (
        19,
        "327712ab373167e8e203cebd6ab43c0802bee12b0dccb1c02f7479fcd0be970d065f418792eeac9f4d39796429c89bcc",
        "conversation excluded documents",
    ),
    (
        20,
        "db9894503ebe5b0ef09730496006da63470d53d1bb59922069dd6c71a64691a42ca398212fa3ff93c92b2e4d43268d98",
        "workflows",
    ),
    (
        21,
        "c12c1078786b991c6c4b9f201c67f3d4400349e6f40dec6b5c14839cac3e480b597206271c038386b41c9687a8aa6997",
        "workflow schedules",
    ),
    (
        22,
        "0045ce754589bd86407fc14b8135daf6b339cfd78b852c1ac6c514b6d1cfe302c9c7a4b0a952cb53f9f30df11bc8e9e6",
        "workflow permissions",
    ),
    (
        23,
        "4f9975e774a6d3751279637e3da598ccc476091264138dbdf203dc9acc31b835a4247b0a7ee6fd8f1b0f497ee90473a0",
        "workflow run inputs",
    ),
    (
        24,
        "bd28417d935dd55e23fc1e50d5961c4b97c4448f4b20825b2025cfa189f9c65f2e9baf35f586463754271bd43c3bb9cb",
        "principal grants",
    ),
    (
        25,
        "c28ad2ea21cb69c5a2c5f25a832cf5289066dfa8078393f59a8562038f957319a9955edc08755ad168b99caa0ce1f30f",
        "apps",
    ),
    (
        26,
        "dc6c780318a8e7676d89949acaae0e18fc432129fb325ac83e2ea5fe340371a405fd9d2dffa668a8fee1d27c6ad06159",
        "app starter id",
    ),
    (
        27,
        "8071ddacacd3b8cd41db5d0128c8ab95f9fd72249ce44f9bb293b25b3dda29d961ce27cd719e4388b2a19e1f49d054e8",
        "page storage",
    ),
    (
        28,
        "ec7e7d9adf2cdb6ed422b8ef3e91154170b6b119a5716f547a6ae9515d56a3a38614cf3172ef0bde5bb93af304c2386a",
        "app inputs",
    ),
    (
        29,
        "f3b8bfa1756eb0c429a57087c092368dae217aa462e49900be13a756bf7d9eff78b8e0dd8c96700a5d1afe810e9cd2a7",
        "app settings",
    ),
    (
        30,
        "bec17c82ddf840261ccb54c1aba18ffad9754dce732c163a22936c2fe2dc9d5e01ab3c373e75b355feeed26cac578888",
        "slides",
    ),
    (
        31,
        "ed27c9c2467dba467745421044bccc27d763a868d81be4aa120fa509db791debad6ed0e0982db872d0757db0546fc4dc",
        "slide themes",
    ),
    (
        32,
        "b3a6636a52ae5646af7f95dd1eb69348f3c1fb15b0f10c1fa1829414b4624f7d9c64714772da2a3a4b17edb8f26d55cc",
        "deck chats",
    ),
    (
        33,
        "1b10eb03167ed5fd076eb480b622aea9dc8dbf47c55530c3c6e2959eb89475bd996978cfe05898acae1c9764fce46b88",
        "research",
    ),
    (
        34,
        "49811481736c8a546e69919e2ef7f14e83accd8b772885dce5703a0025e1fa2719bed81412649fb442afac3a3dd71fbf",
        "drafts",
    ),
    (
        35,
        "7294e3f1e19376bed353ecd723af9081888fcffa8d2d4f00aac4ef62bf1d00842b6fbfa2945263d81f56b66a1112f4bb",
        "draft sources",
    ),
    (
        36,
        "aed67f354d45853c4d610983459333b54f4d4f15f4b59f0ece3394728cc2b84ea265eb837080e2f90274217b4ba2d51a",
        "workflow run results",
    ),
    (
        37,
        "0d29a2385c1e903237a26a72c8bfee928330de7e6145bac353ab31fc38bfb558d076ad25bf86e0a4b4eb997dc2b3fc2f",
        "example items",
    ),
    (
        38,
        "97f8ba0c57a40ebee91b72e84c43ab56428d0072624c5e8faba330902e0d723b3534288f8284eaab1df097ebf261548f",
        "workflow action rules",
    ),
    (
        39,
        "7f7ae4a8d293c1cfebadeb1ecd3863e9254b1177eb2267ba9e5d01680f89c96a31722f167ad68e42dbd562d8d92a8400",
        "workflow run waits",
    ),
    (
        40,
        "0c47c4e0d46b843646e1b7ea675b626c7e97859c52afc20157747a37220069c33925ecea9bfb1c51126e7b4f86d0fa3f",
        "workflow agent calls",
    ),
    (
        41,
        "3158589c2d3a34f1e10ebf5bbc5081423acb9e071592038df1a45cdcbbc3af6048837507ae2370a6b766789b39867fba",
        "workflow command rules",
    ),
    (
        42,
        "930f5d43f0fd2768413b483d7de64418086439d0f7070fc64e6e48e75dc4ba4352a0443a531c9e1922c3448c0e711d4d",
        "agents",
    ),
    (
        43,
        "e131512b1fa7ee25db746960091463adde5e7c8cf9fbe44cc60f24241b7ffcab9593eb2de9a7c83e1bb396daba28d1e2",
        "agent calls",
    ),
    (
        44,
        "f510174f3ca89e91dbcadd843115aae241a0c89c6cc2df50163c49b9da66c908694cc97292c8c69745fe2e4a9ae694db",
        "agent call usage",
    ),
    (
        45,
        "8d491bd07841db68f452e68cc6b4fcc282aee88affc13884cbaf4c38abacc8931744fad78d5640c4def2894005bfe261",
        "workflow routines",
    ),
    (
        46,
        "60de412d612745e91176e2d5f5cfcaca71bd3a0b700b4b478b849d59f46568c2769c842a165caa983a9d472e01472a6e",
        "memory scope",
    ),
    (
        47,
        "8331f4bbc1fc0b34d3cefcbee3c20fe71972d0579d1ce3478dae8f98ddf0c819a6b813bfaff274ff136923f4a2b901d9",
        "connector tool read only",
    ),
    (
        48,
        "8566b5a3f28ecdf34c50fa54fdcfa8c445ab376afd40c173ef56b534562b667dcc65bdaafb8ad5dd63316e878d8cf1a5",
        "projects",
    ),
    (
        49,
        "7abe7a61f5bdf9af8df22fdf3c98c34442ad0f1ccf21f05081d82cbd023998bb8729f52e24729c637ce7b68aa5e0b69b",
        "reply versions",
    ),
    (
        50,
        "ef679682760ab8cc4b3d8139c959699cdc9cb40c438fcda6768adc7ed6dd771bbb8fe4189ef228da9f3d907e38b2c252",
        "app previous version",
    ),
    (
        51,
        "60e252ff5923de066644f7a9747b9fe7ffa6bf2b26cba2f85152db3cd3eae82e777edc6472169087fdd7634eddb60bbb",
        "app provenance",
    ),
];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn shipped_migrations_are_byte_stable() {
    for (version, expected, description) in PINNED {
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == *version)
            .unwrap_or_else(|| {
                panic!(
                    "migration {version} ({description}) has been deleted. Migrations are \
                     forward-only: a database that already applied it has no way back."
                )
            });

        let actual = hex(&migration.checksum);
        assert_eq!(
            &actual, expected,
            "\n\nmigration {version} ({description}) changed.\n\n\
             Every existing database recorded the old checksum, so sqlx will refuse to \
             migrate them on the next launch. `repair_checksum_drift` will rescue the stores \
             whose schema still matches, but any store it cannot vouch for gets backed up to \
             `conduit.sqlite.corrupt-<unix>.bak` and replaced by an empty one.\n\n\
             Revert the edit and put the change in a new numbered migration. Whitespace, line \
             endings, and comments all count — the hash covers the whole file.\n\n\
             If this migration has genuinely never left your machine, update the pinned value \
             above and note it in the commit message.\n"
        );
    }
}

#[test]
fn every_migration_is_pinned() {
    for migration in MIGRATOR.iter() {
        assert!(
            PINNED.iter().any(|(v, _, _)| *v == migration.version),
            "\n\nmigration {} ({}) is not pinned in `PINNED`.\n\n\
             Add it, with the checksum printed by this failure:\n    ({}, \"{}\", \"{}\"),\n\n\
             Unpinned migrations can be edited after release without anything noticing, and \
             the cost of that is every user's local data.\n",
            migration.version,
            migration.description,
            migration.version,
            hex(&migration.checksum),
            migration.description,
        );
    }
}
