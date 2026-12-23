#!/bin/sh
# Keeps AI out of every site of monrak.net but phai-os.monrak.net, which does the same by itself (docs/decisions.md,
# 2026-12-23): an AI collector or answerer gets 404 for every page and a robots.txt that says no; people, Google, Bing
# and Facebook's link cards go on as before. Run on the web server as root; running it again changes nothing.
#
#   sudo sh setup.sh          put it in
#   sudo sh setup.sh remove   take it all out
#
# What it writes: vhost/nginx/0.phai-no-ai.conf (which visitor is an AI), extension/SITE/no-ai.conf where a site has that
# include, else one line at the top of the site's rewrite file, and /www/server/phai-robots/SITE.txt.
# A site's robots.txt is copied there once: after a change of the site's own, delete the copy and run this again.
# A program that calls itself a browser is not known by this: no rule on a name can do that.
set -eu
V=/www/server/panel/vhost
R=/www/server/phai-robots
B=/www/server/phai-no-ai-backup
sites="monrak.net phai-dbstudio.monrak.net phai-desk.monrak.net phai-erp.monrak.net phai-phs.monrak.net phai-sql.monrak.net
phai-studio.monrak.net desktopaccess.monrak.net desktopserver.monrak.net sangtawan.monrak.net"
mark="# phai-no-ai"
nginx_t() { nginx -t > /tmp/phai-no-ai.log 2>&1 || { cat /tmp/phai-no-ai.log; return 1; }; }
out() {
	rm -f "$V/nginx/0.phai-no-ai.conf"
	for s in $sites; do
		rm -f "$V/nginx/extension/$s/no-ai.conf"
		[ ! -f "$V/rewrite/$s.conf" ] || sed -i "/$mark\$/d" "$V/rewrite/$s.conf"
	done
}
if [ "${1:-}" = remove ]; then
	out
	nginx_t
	nginx -s reload
	echo "taken out"
	exit
fi
mkdir -p "$R" "$B"
chmod 755 "$R"
chmod 700 "$B"
for s in $sites; do [ -f "$B/$s.conf" ] || cp -p "$V/rewrite/$s.conf" "$B/$s.conf"; done
out
cat > "$V/nginx/0.phai-no-ai.conf" <<'N'
# phai-no-ai (phai-os website/no-ai/setup.sh): AI collectors and answerers by the names they give themselves.
map $http_user_agent $phai_ai {
    default 0;
    "~*(gptbot|chatgpt|oai-searchbot|claudebot|claude-user|claude-searchbot|claude-web|anthropic|ccbot|perplexity)" 1;
    "~*(bytespider|amazonbot|meta-externalagent|meta-externalfetcher|facebookbot|cohere-|diffbot|duckassistbot)" 1;
    "~*(mistralai|youbot|ai2bot|imagesiftbot|omgili|timpibot|petalbot|deepseekbot|grokbot|xai-bot|webzio)" 1;
    "~*(google-cloudvertexbot|googleother|gemini-deep-research|iaskspider|pangubot|kangaroo bot|icc-crawler)" 1;
}
# robots.txt they may read: it tells them no.
map "$phai_ai:$uri" $phai_ai_out {
    default 0;
    "1:/robots.txt" 0;
    "~^1:" 1;
}
N
for s in $sites; do
	if [ ! -s "$R/$s.txt" ]; then
		cat > "$R/$s.new" <<'N'
# No AI here: not to train on, not to answer from (the owner, 2026-12-23). People and search engines are welcome.
User-agent: GPTBot
User-agent: ChatGPT-User
User-agent: OAI-SearchBot
User-agent: ClaudeBot
User-agent: Claude-User
User-agent: Claude-SearchBot
User-agent: Claude-Web
User-agent: anthropic-ai
User-agent: CCBot
User-agent: PerplexityBot
User-agent: Perplexity-User
User-agent: Bytespider
User-agent: Amazonbot
User-agent: meta-externalagent
User-agent: meta-externalfetcher
User-agent: FacebookBot
User-agent: cohere-ai
User-agent: cohere-training-data-crawler
User-agent: Diffbot
User-agent: DuckAssistBot
User-agent: MistralAI-User
User-agent: YouBot
User-agent: AI2Bot
User-agent: ImagesiftBot
User-agent: Omgilibot
User-agent: omgili
User-agent: Timpibot
User-agent: PetalBot
User-agent: DeepSeekBot
User-agent: GrokBot
User-agent: xAI-Bot
User-agent: Google-CloudVertexBot
User-agent: GoogleOther
User-agent: Gemini-Deep-Research
User-agent: iaskspider
User-agent: PanguBot
User-agent: Kangaroo
User-agent: Webzio-Extended
User-agent: ICC-Crawler
User-agent: Google-Extended
User-agent: Applebot-Extended
Disallow: /

N
		# the site's own words, when it has a robots.txt (a page of HTML is not one)
		h=$s
		[ "$s" != monrak.net ] || h=www.monrak.net
		if curl -sf -m 10 -A phai-setup "https://$h/robots.txt" > "$R/$s.own" && grep -qi '^user-agent' "$R/$s.own" && ! grep -qi '<html' "$R/$s.own"; then
			cat "$R/$s.own" >> "$R/$s.new"
		else
			printf 'User-agent: *\nDisallow:\n' >> "$R/$s.new"
		fi
		rm -f "$R/$s.own"
		chmod 644 "$R/$s.new"
		mv "$R/$s.new" "$R/$s.txt"
	fi
	rule="if (\$phai_ai_out) { return 404; } location = /robots.txt { default_type text/plain; charset utf-8; alias $R/$s.txt; }"
	if grep -q "extension/$s/\*.conf" "$V/nginx/$s.conf"; then
		mkdir -p "$V/nginx/extension/$s"
		echo "$rule $mark" > "$V/nginx/extension/$s/no-ai.conf"
	elif [ -s "$V/rewrite/$s.conf" ]; then
		sed -i "1i $rule $mark" "$V/rewrite/$s.conf"
	else
		echo "$rule $mark" > "$V/rewrite/$s.conf"
	fi
done
if ! nginx_t; then
	out
	nginx_t && echo "nginx does not take it: everything was taken out again, nothing changed" >&2
	exit 1
fi
nginx -s reload
echo "in: $(echo $sites | wc -w) sites"
