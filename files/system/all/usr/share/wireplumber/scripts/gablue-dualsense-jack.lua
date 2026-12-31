-- Gablue : bascule automatique du profil UCM de la DualSense USB quand un
-- casque est branché ou débranché sur la manette.
--
-- Constat (31/12/2026) : le noyau hid-playstation route bien L/R vers le jack
-- dès que le casque est inséré, et le UCM expose les profils Headphones. Mais
-- WirePlumber garde le profil mémorisé « Default (Mic, Speaker) » (mono,
-- envoyé sur le seul canal droit) : find-stored-profile est prioritaire sur
-- find-preferred-profile, et « Default (Mic, Speaker) » reste disponible même
-- jack branché. Résultat : le casque ne joue que d'un seul côté.
--
-- Ce script pose donc le profil Headphones à l'insertion (save=false : le
-- choix mémorisé par l'utilisateur n'est pas écrasé) et revient au profil
-- Speaker au retrait. Les profils Direct / pro-audio / off (masquage BT) sont
-- laissés tels quels.

log = Log.open_topic ("s-gablue-dualsense-jack")
cutils = require ("common-utils")

local function is_dualsense_usb (device)
    local p = device.properties
    if p["device.api"] ~= "alsa" or p["device.bus"] ~= "usb" then
        return false
    end
    local vid = string.lower (p["device.vendor.id"] or "")
    if vid ~= "" and vid ~= "0x054c" then
        return false
    end
    local pid = string.lower (p["device.product.id"] or "")
    if pid == "0x0ce6" or pid == "0x0df2" then
        return true
    end
    local name = string.lower (p["device.name"] or "")
    return string.find (name, "dualsense", 1, true) ~= nil
end

local function route_available (device, direction, name)
    for p in device:iterate_params ("EnumRoute") do
        local route = cutils.parseParam (p, "EnumRoute")
        if route and route.direction == direction and route.name == name then
            return route.available ~= "no"
        end
    end
    return false
end

local function find_profile (device, name)
    for p in device:iterate_params ("EnumProfile") do
        local profile = cutils.parseParam (p, "EnumProfile")
        if profile and profile.name == name and profile.available ~= "no" then
            return profile
        end
    end
    return nil
end

local function current_profile (device)
    for p in device:iterate_params ("Profile") do
        local profile = cutils.parseParam (p, "Profile")
        if profile then
            return profile
        end
    end
    return nil
end

local function set_profile (device, profile)
    local pod = Pod.Object {
        "Spa:Pod:Object:Param:Profile", "Profile",
        index = tonumber (profile.index),
        save = false,
    }
    log:info (device, "Gablue: profil '" .. profile.name .. "' sur " ..
        (device.properties["device.name"] or "?"))
    device:set_params ("Profile", pod)
end

local function evaluate (source)
    local device_om = source:call ("get-object-manager", "device")
    for device in device_om:iterate () do
        if is_dualsense_usb (device) then
            local cur = current_profile (device)
            if cur then
                local hp = route_available (device, "Output", "[Out] Headphones")
                local mic = route_available (device, "Input", "[In] Headset")
                local target = nil
                if hp then
                    if cur.name == "Default (Mic, Speaker)" or
                        cur.name == "Default (Headset, Speaker)" then
                        target = mic and "Default (Headphones, Headset)" or
                            "Default (Headphones, Mic)"
                    end
                else
                    if cur.name == "Default (Headphones, Headset)" or
                        cur.name == "Default (Headphones, Mic)" then
                        target = mic and "Default (Headset, Speaker)" or
                            "Default (Mic, Speaker)"
                    end
                end
                if target then
                    local profile = find_profile (device, target)
                    if profile then
                        set_profile (device, profile)
                    end
                end
            end
        end
    end
end

local function push_evaluate (event)
    event:get_source ():call ("push-event", "gablue-dualsense-jack/evaluate", nil, nil)
end

local function push_evaluate_later (event)
    local source = event:get_source ()
    Core.timeout_add (150, function ()
        source:call ("push-event", "gablue-dualsense-jack/evaluate", nil, nil)
    end)
end

SimpleEventHook {
    name = "gablue-dualsense-jack/evaluate",
    interests = {
        EventInterest {
            Constraint { "event.type", "=", "gablue-dualsense-jack/evaluate" },
        },
    },
    execute = function (event)
        evaluate (event:get_source ())
    end,
}:register ()

SimpleEventHook {
    name = "gablue-dualsense-jack/on-device-added",
    interests = {
        EventInterest {
            Constraint { "event.type", "=", "device-added" },
        },
    },
    execute = push_evaluate_later,
}:register ()

SimpleEventHook {
    name = "gablue-dualsense-jack/on-device-params-changed",
    interests = {
        EventInterest {
            Constraint { "event.type", "=", "device-params-changed" },
            Constraint { "event.subject.param-id", "c", "Profile", "EnumProfile", "EnumRoute" },
            Constraint { "device.api", "=", "alsa" },
        },
    },
    execute = push_evaluate,
}:register ()

-- Si le script est chargé alors que la manette est déjà là (redémarrage de
-- WirePlumber), évalue une fois les objets présents.
Core.timeout_add (500, function ()
    local source = Plugin.find ("standard-event-source")
    if source then
        source:call ("push-event", "gablue-dualsense-jack/evaluate", nil, nil)
    end
end)
