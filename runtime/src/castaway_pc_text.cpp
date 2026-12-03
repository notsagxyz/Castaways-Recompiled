// PC wording for the tutorial lines that talk about the Wii Remote and the Nunchuk.
//
// Every Apt text box lays its text out through AptParagraph::Build, which gets the final string
// (variables filled in, <BUTTON_xx> tags still there). The wrapper below rewrites the Wii phrases
// in that string before Build sees it: "point the Wii Remote away" becomes leaving the mouse still
// (wii_remote_input.cpp sends the pointer away after 1.5 s), "point at the screen" becomes moving
// the mouse, the Nunchuk becomes the keyboard, and tilting it to choose among an object's actions
// becomes clicking the one you want (the action list follows the pointer too). Only short
// phrases are matched, so the game's own text stays in the game files. Every language on the
// disc is covered; the messages about the controller connection and batteries are left alone.
// It follows the Options choice "On-screen buttons": with the Wii buttons the game's text
// is left alone.
//
// The rewritten string goes to guest memory from the game's own operator new[], once per distinct
// result, and is kept: Build may keep pointers into it, and there are only a few such lines.

#include "abi_bridge.h"
#include "castaway_button_icons.h"
#include "memory.h"

#include <array>
#include <cstdint>
#include <mutex>
#include <string>
#include <string_view>
#include <unordered_map>

extern "C" void func_80202838(CpuContext* ctx);  // AptParagraph::Build(..., unsigned short* text)

namespace {
constexpr uint32_t kOperatorNewArray = 0x8025B670u;  // operator new[](unsigned long)
constexpr size_t kMaxChars = 4096;

struct Rule {
    std::u16string_view from;  // a space here also matches the game's non-breaking "_" and U+00A0
    std::u16string_view to;
};

// Longest phrases first: a rule never sees text an earlier rule wrote.
constexpr std::array kRules = {
    // English
    Rule{u"Point the Wii Remote away from the screen", u"Leave the mouse still for a moment"},
    Rule{u"Now Point the Wii Remote at the screen", u"Now move the mouse"},
    Rule{u"Point the Wii Remote at the screen", u"Move the mouse"},
    Rule{u"point the Wii Remote at the screen", u"move the mouse"},
    Rule{u"with the Wii Remote is pointed at the screen", u"when the mouse moves"},
    Rule{u"when the Wii Remote is pointed at the screen", u"when the mouse moves"},
    Rule{u"when the Wii Remote is pointed away", u"when the mouse is left still"},
    Rule{u"with the Wii Remote pointed away", u"with the mouse left still"},
    Rule{u"The Wii Remote is for", u"The mouse is for"},
    Rule{u"mostly with the Nunchuk", u"mostly with the keyboard"},
    Rule{u"Tilt the Nunchuk up and down", u"Click"},
    Rule{u"tilt the Nunchuk up or down", u"click"},
    Rule{u"tilt the Nunchuck up or down", u"click"},
    // Spanish
    Rule{u"Apunta con el mando de Wii fuera de la pantalla", u"Deja el ratón quieto un momento"},
    Rule{u"cuando el mando de Wii apunta fuera de la pantalla", u"cuando dejas el ratón quieto"},
    Rule{u"cuando el mando de Wii apunta a la pantalla", u"cuando mueves el ratón"},
    Rule{u"con el mando de Wii apuntando en otra dirección", u"con el ratón quieto"},
    Rule{u"apunta con el mando de Wii a la pantalla", u"mueve el ratón"},
    Rule{u"apunta a la pantalla con el mando de Wii", u"mueve el ratón"},
    Rule{u"El mando de Wii se emplea", u"El ratón se emplea"},
    Rule{u"con el mando de Wii y", u"con el ratón y"},
    Rule{u"básicamente con el Nunchuk", u"básicamente con el teclado"},
    Rule{u"Inclina el Nunchuk hacia delante y hacia atrás", u"Haz clic"},
    Rule{u"inclina el Nunchuk hacia delante o hacia atrás", u"haz clic"},
    // French
    Rule{u"quand vous ne pointez plus l'écran avec la télécommande Wii", u"quand vous laissez la souris immobile"},
    Rule{u"Pointez à nouveau l'écran", u"Bougez à nouveau la souris"},
    Rule{u"quand vous pointez l'écran avec la télécommande Wii", u"quand vous bougez la souris"},
    Rule{u"quand vous ne pointez pas l'écran", u"quand la souris reste immobile"},
    Rule{u"Lorsque vous pointez l'écran avec la télécommande Wii", u"Lorsque vous bougez la souris"},
    Rule{u"Ne pointez pas l'écran avec la télécommande Wii", u"Laissez la souris immobile"},
    Rule{u"pointez l'écran avec la télécommande Wii", u"bougez la souris"},
    Rule{u"avec la télécommande Wii et", u"avec la souris et"},
    Rule{u"essentiellement avec le Nunchuk", u"essentiellement avec le clavier"},
    Rule{u"Inclinez le Nunchuk vers le haut ou le bas", u"Cliquez"},
    Rule{u"inclinez le Nunchuk vers le haut ou le bas", u"cliquez"},
    // German
    Rule{u"Zeige nun mit der Wii-Fernbedienung auf den Bildschirm", u"Bewege nun die Maus"},
    Rule{u"zeige mit der Wii-Fernbedienung auf den Bildschirm", u"bewege die Maus"},
    Rule{u"wenn du mit der Wii-Fernbedienung auf den Bildschirm zeigst", u"wenn du die Maus bewegst"},
    Rule{u"wenn du die Wii-Fernbedienung wegziehst", u"wenn du die Maus kurz nicht bewegst"},
    Rule{u"Bewege die Wii-Fernbedienung vom Bildschirm weg", u"Lass die Maus einen Moment ruhen"},
    Rule{u"Mit der Wii-Fernbedienung bedienst", u"Mit der Maus bedienst"},
    Rule{u"hauptsächlich mit dem Nunchuk", u"hauptsächlich mit der Tastatur"},
    Rule{u"Neige das Nunchuk nach oben und unten", u"Klicke"},
    // Italian
    Rule{u"quando il telecomando Wii viene puntato verso lo schermo", u"quando muovi il mouse"},
    Rule{u"quando il telecomando Wii viene puntato altrove", u"quando il mouse resta fermo"},
    Rule{u"quando il telecomando Wii è puntato lontano da esso", u"quando il mouse resta fermo"},
    Rule{u"Punta il telecomando Wii lontano dallo schermo", u"Lascia fermo il mouse per un momento"},
    Rule{u"punta il telecomando Wii verso lo schermo", u"muovi il mouse"},
    Rule{u"Il telecomando Wii serve", u"Il mouse serve"},
    Rule{u"soprattutto usando il Nunchuk", u"soprattutto usando la tastiera"},
    Rule{u"Inclina il Nunchuk verso l'alto e il basso", u"Fai clic"},
    Rule{u"inclina il Nunchuk verso l'alto e il basso", u"fai clic"},
    // Dutch
    Rule{u"als je met de Wii-afstandsbediening op het scherm richt", u"als je de muis beweegt"},
    Rule{u"als je de Wii-afstandsbediening weg van het scherm richt", u"als je de muis even stilhoudt"},
    Rule{u"als je de Wii-afstandsbediening ergens anders op richt", u"als je de muis stilhoudt"},
    Rule{u"Richt nu met de Wii-afstandsbediening op het scherm", u"Beweeg nu de muis"},
    Rule{u"Richt met de Wii-afstandsbediening op het scherm", u"Beweeg de muis"},
    Rule{u"Richt de Wii-afstandsbediening weg van het scherm", u"Laat de muis even stilliggen"},
    Rule{u"De Wii-afstandsbediening gebruik je", u"De muis gebruik je"},
    Rule{u"voornamelijk met de Nunchuk", u"voornamelijk met het toetsenbord"},
    Rule{u"Kantel de Nunchuk naar voren en naar achteren", u"Klik"},
    Rule{u"kantel je de Nunchuk naar voren of naar achteren", u"klik je"},
    // Portuguese
    Rule{u"quando o Comando Wii é apontado para outro lado", u"quando o rato fica parado"},
    Rule{u"quando o Comando Remoto Wii é apontado para o ecrã", u"quando o rato se move"},
    Rule{u"com o Comando Remoto Wii apontado para longe", u"com o rato parado"},
    Rule{u"Aponte o Comando Wii para fora do ecrã", u"Deixe o rato parado por um momento"},
    Rule{u"aponte o Comando Wii para o ecrã", u"mova o rato"},
    Rule{u"O Comando Wii é usado", u"O rato é usado"},
    Rule{u"principalmente com o Nunchuk", u"principalmente com o teclado"},
    Rule{u"Incline o Nunchuk para frente e para trás", u"Clique"},
    Rule{u"incline o Nunchuk para cima e para baixo", u"clique"},
    // Polish
    Rule{u"gdy kontroler Wii Remote nie wskazuje ekranu", u"gdy myszka się nie rusza"},
    Rule{u"gdy kontroler Wii Remote wskazuje ekran", u"gdy poruszysz myszką"},
    Rule{u"wskaż kontrolerem Wii Remote ekran", u"porusz myszką"},
    Rule{u"Odsuń Wii Remote od ekranu", u"Zostaw myszkę na chwilę w spokoju"},
    Rule{u"Wii Remote wywołuje", u"Myszka wywołuje"},
    Rule{u"za pomocą Nunchuka. Za jego pomocą", u"za pomocą klawiatury. Za jej pomocą"},
    Rule{u"Przechylaj Nunchuk w górę i w dół", u"Kliknij"},
    Rule{u"przechylaj Nunchuk w górę i w dół", u"kliknij"},
    // Danish
    Rule{u"forsvinder, når Wii-fjernbetjeningen peges mod skærmen", u"forsvinder, når musen holdes stille"},
    Rule{u"når Wii-fjernbetjeningen peges mod skærmen", u"når musen bevæges"},
    Rule{u"med Wii-fjernbetjeningen peget væk", u"med musen i ro"},
    Rule{u"Peg Wii-fjernbetjeningen væk fra skærmen", u"Lad musen ligge stille et øjeblik"},
    Rule{u"Peg Wii-fjernbetjeningen mod skærmen", u"Bevæg musen"},
    Rule{u"Peg din Wii-fjernbetjening mod skærmen", u"Bevæg musen"},
    Rule{u"Peg med Wii-fjernbetjeningen på skærmen", u"Bevæg musen"},
    Rule{u"Wii-fjernbetjeningen er til", u"Musen er til"},
    Rule{u"mest med Nunchuk-controlleren. Den", u"mest med tastaturet. Det"},
    Rule{u"Vip Nunchuk-controlleren op og ned", u"Klik"},
    Rule{u"vippe Nunchuk-controlleren op og ned", u"klikke"},
    // Norwegian
    Rule{u"ved å peke på skjermen med Wii-fjernkontrollen", u"ved å bevege musen"},
    Rule{u"når du peker på skjermen med Wii-fjernkontrollen", u"når du beveger musen"},
    Rule{u"når du peker bort med Wii-fjernkontrollen", u"når du lar musen ligge i ro"},
    Rule{u"når Wii-fjernkontrollen ikke peker på skjermen", u"når musen ligger i ro"},
    Rule{u"Nå kan du peke med Wii-fjernkontrollen på skjermen", u"Nå kan du bevege musen"},
    Rule{u"Pek bort fra skjermen med Wii-fjernkontrollen", u"La musen ligge i ro en liten stund"},
    Rule{u"Wii-fjernkontrollen er til brukergrensesnittet", u"Musen er til brukergrensesnittet"},
    Rule{u"stort sett nunchuken", u"stort sett tastaturet"},
    Rule{u"Den kontrollerer simmen", u"Det kontrollerer simmen"},
    Rule{u"Tilt nunchuken opp og ned", u"Klikk"},
    Rule{u"tilter du nunchuken opp eller ned", u"klikker du"},
    // Swedish
    Rule{u"Wii-fjärrkontrollen är till för", u"Musen är till för"},
    Rule{u"Rikta Wii-fjärrkontrollen bort från skärmen", u"Låt musen ligga still en stund"},
    // Finnish
    Rule{u"kun Wii-ohjaimella osoitetaan muualle", u"kun hiiri on hetken paikallaan"},
    Rule{u"kun ruutua osoitetaan Wii-ohjaimella", u"kun hiirtä liikutetaan"},
    Rule{u"jos Wii-ohjain osoittaa muualle", u"jos hiiri on paikallaan"},
    Rule{u"Osoita Wii-ohjaimella pois ruudulla", u"Pidä hiirtä hetki paikallaan"},
    Rule{u"Osoita nyt ruutua Wii-ohjaimella", u"Liikuta nyt hiirtä"},
    Rule{u"osoittamalla ruutua Wii-ohjaimella", u"liikuttamalla hiirtä"},
    Rule{u"Wii-ohjain on ohjauspaneelia", u"Hiiri on ohjauspaneelia"},
    Rule{u"ohjataan Nunchuk-ohjaimella", u"ohjataan näppäimistöllä"},
    Rule{u"kallistamalla Nunchuk-ohjainta ylös ja alas", u"napsauttamalla sitä"},
    Rule{u"nostamalla tai laskemalla Nunchuk-ohjainta", u"napsauttamalla sitä"},
    // Every language: the small C sits on a blue ball drawn by a second texture that the
    // keyboard picture does not replace; 0x06 is the same C button at the usual icon size.
    Rule{u"<BUTTON_22>", u"<BUTTON_06>"},
};

bool MatchAt(const std::u16string& text, size_t at, std::u16string_view pattern) {
    if (at + pattern.size() > text.size()) return false;
    for (size_t i = 0; i < pattern.size(); ++i) {
        const char16_t c = text[at + i];
        if (pattern[i] == u' ' ? (c != u' ' && c != u'_' && c != u'\u00A0') : c != pattern[i]) return false;
    }
    return true;
}

bool Rewrite(std::u16string& text) {
    bool changed = false;
    for (const Rule& rule : kRules) {
        for (size_t at = 0; at + rule.from.size() <= text.size();) {
            if (MatchAt(text, at, rule.from)) {
                text.replace(at, rule.from.size(), rule.to);
                at += rule.to.size();
                changed = true;
            } else {
                ++at;
            }
        }
    }
    return changed;
}

// Quick filter: every rule names the Wii Remote, the Nunchuk or the small C button.
bool MayMatch(const std::u16string& text) {
    // "unchuk" also catches the Norwegian "nunchuken"; "Nunchuck" is a typo in one English line.
    return text.find(u"Wii") != std::u16string::npos || text.find(u"unchuk") != std::u16string::npos ||
           text.find(u"Nunchuck") != std::u16string::npos || text.find(u"<BUTTON_22>") != std::u16string::npos;
}

std::mutex g_mutex;
// Source text -> guest copy of its rewrite (0 = nothing to change).
std::unordered_map<std::u16string, uint32_t> g_rewrites;

uint32_t GuestCopy(CpuContext* ctx, const std::u16string& text) {
    CpuContext call = *ctx;
    call.gpr[3] = static_cast<uint32_t>((text.size() + 1) * 2);
    InvokeIndirectCpu(kOperatorNewArray, &call);
    const uint32_t address = call.gpr[3];
    if (address == 0) return 0;
    for (size_t i = 0; i < text.size(); ++i) {
        Memory::Write16(address + static_cast<uint32_t>(i * 2), static_cast<uint16_t>(text[i]));
    }
    Memory::Write16(address + static_cast<uint32_t>(text.size() * 2), 0);
    return address;
}

// The rewritten copy of the guest string at `address`, or 0 to keep it.
uint32_t Replacement(CpuContext* ctx, uint32_t address) {
    std::u16string text;
    for (size_t i = 0; i < kMaxChars; ++i) {
        const uint16_t c = Memory::Read16(address + static_cast<uint32_t>(i * 2));
        if (c == 0) break;
        text.push_back(static_cast<char16_t>(c));
    }
    if (!MayMatch(text)) return 0;
    std::lock_guard<std::mutex> lock(g_mutex);
    if (const auto it = g_rewrites.find(text); it != g_rewrites.end()) return it->second;
    std::u16string rewritten = text;
    const uint32_t copy = Rewrite(rewritten) ? GuestCopy(ctx, rewritten) : 0;
    g_rewrites.emplace(std::move(text), copy);
    return copy;
}
} // namespace

extern "C" void AptParagraph_Build_Castaway(CpuContext* ctx) {
    const uint32_t text = ctx->gpr[8];
    if (text != 0 && CastawayButtonIcons::Enabled()) {
        try {
            if (const uint32_t copy = Replacement(ctx, text)) {
                ctx->gpr[8] = copy;
            }
        } catch (const Memory::AccessViolation&) {
        }
    }
    func_80202838(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x80202838, AptParagraph_Build_Castaway, "AptParagraph_Build_Castaway");
