<?php
// The cases of phs's preg test: `php82 cases.php > cases.json` writes what PHP 8.2 answers.
$cases = [
    // the ERP's own
    ['match', '/\D/', '12a3'],
    ['match', '/^\d{4}-\d{2}-\d{2}$/', '2026-12-13'],
    ['match', '/^\d{4}-\d{2}-\d{2}$/', "2026-12-13\n"],
    ['match', '/^\d{4}-(0[1-9]|1[0-2])$/D', "2026-12\n"],
    ['match', '/^\d{4}-(0[1-9]|1[0-2])$/D', '2026-13'],
    ['match', '/^\d{4}-(0[1-9]|1[0-2])$/D', '2026-09'],
    ['replace', '/[^A-Za-z0-9._-]/', '_', 'ใบเสร็จ 2026/01.pdf'],
    ['match', '/^[a-zA-Z0-9_]{1,80}$/', 'abc_DEF_9'],
    ['split', '/\s+/', " a  b\tc\n"],
    ['match', '/^[\x20-\x7e]*$/', 'hello ~'],
    ['match', '/^[\x20-\x7e]*$/', 'ไทย'],
    ['match', '/^-?\d+$/', '-42'],
    ['split', '/\s*[(,]/u', 'decimal(12, 2)'],
    ['match', '/^#[0-9a-f]{6}$/i', '#A1b2C3'],
    ['match', '/\s*\d+(\.\d+)?\s*%\s*$/u', 'ภาษี 7.5 %'],
    ['replace', '/[^a-z_]/i', '', 'Hello_World-9'],
    ['match', '/(\d+)\s+(\d+)/', 'obj 12   0 R'],
    ['match', '#^https?://[^\s/]+(/\S*)?$#', 'https://phai.monrak.net/a/b?x=1'],
    ['match', '#^https?://[^\s/]+(/\S*)?$#', 'https://phai.monrak.net'],
    ['match', '#^data:[^;,]*;base64,(.+)$#s', "data:image/png;base64,AAA\nBBB"],
    ['match', '#^(\d[\d/\-]*)?\s*(.*)$#u', '12/3 ถนนสุขุมวิท'],
    ['match', '#^(\d[\d/\-]*)?\s*(.*)$#u', 'ถนนสุขุมวิท'],
    ['match', '/trailer\s*<<(.*?)>>\s*startxref\s+\d+\s+%%EOF\s*$/s', "x\ntrailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n123\n%%EOF\n"],
    ['match', '/^FROM\s+([a-z0-9_]+)(?:\s+(?!WHERE\b|LEFT\b|JOIN\b|INNER\b)([a-z][a-z0-9_]*))?/i', 'FROM orders o WHERE x'],
    ['match', '/^FROM\s+([a-z0-9_]+)(?:\s+(?!WHERE\b|LEFT\b|JOIN\b|INNER\b)([a-z][a-z0-9_]*))?/i', 'from orders WHERE x'],
    ['match', '/^(เขต|อำเภอ|อ\.|แขวง|ตำบล|ต\.|จังหวัด|จ\.)/u', 'อ.เมือง'],
    ['match', '/^(|th|tha|thailand|ไทย|ประเทศไทย)$/iu', 'Thailand'],
    ['match', '/^(|th|tha|thailand|ไทย|ประเทศไทย)$/iu', ''],
    ['match', '/\p{Thai}/u', 'abc ก'],
    ['match', '/\p{Thai}/u', 'abc'],
    ['match', '/^[\pL\pN._-]+$/uD', 'สมชาย_01.txt'],
    ['match', '/^[\pL\pN._-]+$/uD', 'สมชาย 01'],
    ['match', '/\G(\d+)\s+(\d+)\s+obj/', '12 0 obj', 0, 0],
    ['match', '/\G(\d+)\s+(\d+)\s+obj/', 'x 12 0 obj', 0, 0],
    ['match', '/\G(\d+)\s+(\d+)\s+obj/', 'x 12 0 obj', 0, 2],
    ['match', '/(?<![0-9])(\d{1,10})\s+(\d{1,5})\s+obj\b/', 'a12 0 obj', 0, 0],
    ['match', '/(?<![0-9])(\d{1,10})\s+(\d{1,5})\s+obj\b/', '5 0 objx 7 1 obj', 0, 0],
    ['replace', '/#([0-9A-Fa-f]{2})/', '[$1]', '/A#20B#2f'],
    ['match', "/for key '(?:\\w+\\.)?(\\w+)'/", "Duplicate entry 'x' for key 'users.email'"],
    ['match', "/\\(((?:[^()']|'(?:[^'\\\\]|\\\\.|'')*')*)\\)/u", "enum('a','b''c','ไทย')"],
    ['match', '/^s(\d+)$/', 's12'],
    ['match', '/\s+\d{2}:\d{2}(:\d{2})?$/', '2026-12-13 10:30'],
    ['match', '/^\./m', "a\n.b"],
    ['match', '/-----[^-]+-----|\s+/', "-----BEGIN KEY-----\nabc"],
    ['replace', '/-----[^-]+-----|\s+/', '', "-----BEGIN KEY-----\nab c\n-----END KEY-----\n"],
    // groups, names, flags
    ['match', '/(?<year>\d{4})-(?<m>\d\d)(-(\d\d))?/', 'on 2026-12 ok'],
    ['match', '/(?P<w>\w+) (?P=w)/', 'the the end'],
    ['match', '/(a)(b)?(c)/', 'ac'],
    ['match', '/(a)(b)?(c)?/', 'a'],
    ['match', '/(a)(b)?(c)?/', 'a', 512],
    ['match', '/(a)(b)?/', 'xab', 256],
    ['match', '/(\w)\1/', 'abccd'],
    ['match', '/a.c/', "a\nc"],
    ['match', '/a.c/s', "a\nc"],
    ['match', '/^b$/m', "a\nb\nc"],
    ['match', '/colou?r/i', 'COLOR'],
    ['match', '/a{2,3}?/', 'aaaa'],
    ['match', '/<.+?>/', '<a><b>'],
    ['match', '/<.+>/', '<a><b>'],
    ['match', '/x*/', 'abc'],
    ['match', '/(?i)abc/', 'ABC'],
    ['match', '/a(?i:b)c/', 'aBc'],
    ['match', '/a(?i:b)c/', 'aBC'],
    ['match', '/\bcat\b/', 'concat cat'],
    ['match', '/\Bcat/', 'concat'],
    ['match', '/[[:digit:]]+/', 'ab123'],
    ['match', '/[\d-]+/', 'x12-3y'],
    ['match', '/[a\-z]+/', 'q-a-z'],
    ['match', '/\w+/u', 'ภาษาไทย abc'],
    ['match', '/\w+/', 'ภาษาไทย abc'],
    ['match', '/\d+/u', 'เลข ๑๒๓ 45'],
    ['match', '/^.{3}$/u', 'กขค'],
    ['match', '/^.{3}$/', 'กขค'],
    ['match', '/(?=\d{3})\d/', 'a12345'],
    ['match', '/\d(?!px)/', '1px2em'],
    ['match', '/(?<=\$)\d+/', 'cost $45'],
    ['match', '/(?<=ab|xy)z/', 'xyz'],
    ['match', '/(a|ab)(c|bcd)(d*)/', 'abcd'],
    ['match', '/^(a+)+$/', str_repeat('a', 30) . 'b'],
    ['match', '/\x{0E01}+/u', 'ขกกค'],
    ['match', '/a\Qb.c\Ed/', 'ab.cd'],
    ['match', '/ a b # comment
               c /x', 'abc'],
    ['match', '/(\d+)/', 'a1b22', 0, 2],
    ['match', '/(\d+)/', 'a1b22', 0, -2],
    // errors
    ['match', '/(abc/', 'abc'],
    ['match', 'abc', 'abc'],
    ['match', '/abc/k', 'abc'],
    // match_all
    ['all', '/\d+/', 'a1b22c333'],
    ['all', '/(\w)(\d)?/', 'a1 b c3'],
    ['all', '/(\w)(\d)?/', 'a1 b c3', 2],
    ['all', '/(?<k>\w+)=(?<v>\w*)/', 'a=1&b=&c=3'],
    ['all', '/(?<k>\w+)=(?<v>\w*)/', 'a=1&b=&c=3', 2],
    ['all', '/x*/', 'axb'],
    ['all', '/\b/u', 'ab cd'],
    ['all', '/\d/', 'none'],
    ['all', '/(\d)/', '12', 256],
    // replace
    ['replace', '/(\w+) (\w+)/', '$2 ${1}!', 'hello world'],
    // the replacement's escapes as PHP's preg_do_repl reads them: a \ or $ after a \ written as
    // text is that character alone (phs convert's ereg_replace pattern writes $ as \$)
    ['replace', '/(b)/', '\$0', 'abc'],
    ['replace', '/(b)/', '$$0', 'abc'],
    ['replace', '/(b)/', '\\\\1', 'abc'],
    ['replace', '/(b)/', '\\\\\\1', 'abc'],
    ['replace', '/(b)/', 'a\\', 'abc'],
    ['replace', '/(b)/', '\\', 'abc'],
    ['replace', '/(b)/', '$', 'abc'],
    ['replace', '/(b)/', '\{1}', 'abc'],
    ['replace', '/(b)/', '\\$1', 'abc'],
    ['replace', '/(b)/', '$12', 'abc'],
    ['replace', '/(b)/', '\x', 'abc'],
    ['replace', '/(\w+) (\w+)/', '\2 \1 \\\\ $3', 'hello world'],
    ['replace', '/a/', 'b', 'aaaa', 2],
    ['replace', '/x*/', '-', 'abc'],
    ['replace', '/\s+/u', ' ', "ก   ข\t\nค"],
    ['replace', ['/a/', '/b/'], ['b', 'c'], 'ab'],
    ['replace', ['/a/', '/b/'], 'z', 'abc'],
    ['replace', '/o/', '0', ['k1' => 'foo', 'k2' => 'bar']],
    ['replace', '/(/', 'x', 'abc'],
    ['replace', '/^/m', '> ', "a\nb"],
    ['replace', '/$/m', ';', "a\nb\n"],
    // callback
    ['callback', '/\d+/', 'abc 12 and 7'],
    ['callback', '/(?<n>\d)(x)?/', '1x2'],
    // split
    ['split', '//', 'abc'],
    ['split', '//u', 'กขค', -1, 1],
    ['split', '/,/', 'a,b,,c,'],
    ['split', '/,/', 'a,b,,c,', -1, 1],
    ['split', '/,/', 'a,b,c', 2],
    ['split', '/(,)/', 'a,b', -1, 2],
    ['split', '/(-)|(\+)/', 'a-b+c', -1, 2],
    ['split', '/ /', 'a b', -1, 4],
    ['split', '/\d/', '1a2'],
    ['split', '/x/', ''],
    ['split', '/x/', '', -1, 1],
    // quote and grep
    ['quote', 'a.b*c?d[e]^$(f){g}=!<h>|:-#/ ไทย', '/'],
    ['quote', "a\0b#", null],
    ['grep', '/^\d+$/', ['a' => '1', 'b' => 'x', 'c' => '23']],
];

$out = [];
foreach ($cases as $c) {
    $fn = $c[0];
    $r = null;
    $m = null;
    $n = null;
    set_error_handler(fn() => true);
    switch ($fn) {
        case 'match':
            $r = preg_match($c[1], $c[2], $m, $c[3] ?? 0, $c[4] ?? 0);
            break;
        case 'all':
            $r = preg_match_all($c[1], $c[2], $m, $c[3] ?? PREG_PATTERN_ORDER);
            break;
        case 'replace':
            $r = preg_replace($c[1], $c[2], $c[3], $c[4] ?? -1, $n);
            break;
        case 'callback':
            $r = preg_replace_callback($c[1], fn($x) => '<' . json_encode($x, JSON_UNESCAPED_UNICODE) . '>', $c[2], -1, $n);
            break;
        case 'split':
            $r = preg_split($c[1], $c[2], $c[3] ?? -1, $c[4] ?? 0);
            break;
        case 'quote':
            $r = preg_quote($c[1], $c[2]);
            break;
        case 'grep':
            $r = preg_grep($c[1], $c[2]);
            break;
    }
    restore_error_handler();
    $out[] = ['case' => $c, 'r' => $r, 'm' => $m, 'n' => $n];
}
echo json_encode($out, JSON_UNESCAPED_UNICODE | JSON_PRETTY_PRINT | JSON_PRESERVE_ZERO_FRACTION), "\n";
