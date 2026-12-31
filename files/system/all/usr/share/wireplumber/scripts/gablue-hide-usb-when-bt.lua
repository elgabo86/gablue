-- Gablue : masque la carte audio USB d'une manette Sony (DualSense/DS4)
-- quand son audio Bluetooth est actif dans PipeWire (sink/source créés par
-- dualsense-neo ou gablue-ds4bt), et ne la restaure qu'à la disparition du
-- nœud Bluetooth. Le profil visé est « off » (sink + micro USB disparaissent
-- des listes KDE/applis) ; au retour, on rejoue le pipeline normal de
-- sélection de profil (priorités 60-dualsense.conf, meilleur profil DS4).
--
-- Équivalences :
--   DualSense : nœuds BT « dualsense-neo » / « ds-mic »  <-> carte USB 054c:0ce6/0df2
--   DS4       : nœud BT   « ds4_headphones »            <-> carte USB 054c:05c4/09cc
-- Une manette BT sans service audio actif (option Gablue Manager décochée,
-- service arrêté) n'a pas de nœud BT : sa carte USB reste donc visible.

log = Log.open_topic ("s-gablue-usb-hide")
cutils = require ("common-utils")

local hidden = {}

local function is_usb_alsa (device)
  local p = device.properties
  return p["device.api"] == "alsa" and p["device.bus"] == "usb"
end

local function is_sony (device)
  local vid = string.lower (device.properties["device.vendor.id"] or "")
  return vid == "" or vid == "0x054c"
end

local function is_dualsense_usb (device)
  if not is_usb_alsa (device) or not is_sony (device) then
    return false
  end
  local p = device.properties
  local pid = string.lower (p["device.product.id"] or "")
  if pid == "0x0ce6" or pid == "0x0df2" then
    return true
  end
  local name = string.lower (p["device.name"] or "")
  return string.find (name, "dualsense", 1, true) ~= nil
end

local function is_ds4_usb (device)
  if not is_usb_alsa (device) or not is_sony (device) then
    return false
  end
  local p = device.properties
  local pid = string.lower (p["device.product.id"] or "")
  if pid == "0x05c4" or pid == "0x09cc" then
    return true
  end
  local name = string.lower (p["device.name"] or "")
  return string.find (name, "dualshock", 1, true) ~= nil or
      string.find (name, "dual_shock", 1, true) ~= nil
end

local function has_node (node_om, node_name)
  for node in node_om:iterate () do
    if node.properties["node.name"] == node_name then
      return true
    end
  end
  return false
end

local function find_profile (device, name)
  for p in device:iterate_params ("EnumProfile") do
    local prof = cutils.parseParam (p, "EnumProfile")
    if prof and prof.name == name then
      return prof
    end
  end
  return nil
end

local function current_profile (device)
  for p in device:iterate_params ("Profile") do
    return cutils.parseParam (p, "Profile")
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
  local node_om = source:call ("get-object-manager", "node")
  local device_om = source:call ("get-object-manager", "device")
  local ds_bt = has_node (node_om, "dualsense-neo") or
      has_node (node_om, "ds-mic")
  local ds4_bt = has_node (node_om, "ds4_headphones")

  for device in device_om:iterate () do
    local ds_usb = is_dualsense_usb (device)
    local ds4_usb = is_ds4_usb (device)
    if ds_usb or ds4_usb then
      local name = device.properties["device.name"] or ""
      local bt = (ds_usb and ds_bt) or (ds4_usb and ds4_bt)
      local cur = current_profile (device)
      if bt then
        if cur and cur.name ~= "off" then
          local off = find_profile (device, "off")
          if off then
            hidden[name] = true
            set_profile (device, off)
          end
        end
      elseif hidden[name] then
        hidden[name] = nil
        if cur and cur.name == "off" then
          -- Rejoue find-preferred / find-best : le profil préféré revient
          -- (Headphones si jack branché, sinon Default (Mic, Speaker)).
          source:call ("push-event", "select-profile", device, nil)
        end
      end
    end
  end
end

local function push_evaluate (event)
  event:get_source ():call ("push-event", "gablue-usb-hide/evaluate", nil, nil)
end

local function push_evaluate_later (event)
  local source = event:get_source ()
  Core.timeout_add (150, function ()
    source:call ("push-event", "gablue-usb-hide/evaluate", nil, nil)
  end)
end

SimpleEventHook {
  name = "gablue-usb-hide/evaluate",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "gablue-usb-hide/evaluate" },
    },
  },
  execute = function (event)
    evaluate (event:get_source ())
  end,
}:register ()

SimpleEventHook {
  name = "gablue-usb-hide/on-node-added",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-added" },
    },
  },
  execute = push_evaluate,
}:register ()

SimpleEventHook {
  name = "gablue-usb-hide/on-node-removed",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-removed" },
    },
  },
  execute = push_evaluate_later,
}:register ()

SimpleEventHook {
  name = "gablue-usb-hide/on-device-added",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "device-added" },
    },
  },
  execute = push_evaluate_later,
}:register ()

SimpleEventHook {
  name = "gablue-usb-hide/on-device-removed",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "device-removed" },
    },
  },
  execute = function (event)
    local device = event:get_subject ()
    local name = device and device.properties["device.name"]
    if name then
      hidden[name] = nil
    end
  end,
}:register ()

SimpleEventHook {
  name = "gablue-usb-hide/on-profile-changed",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "device-params-changed" },
      Constraint { "event.subject.param-id", "c", "Profile", "EnumProfile" },
      Constraint { "device.api", "=", "alsa" },
    },
  },
  execute = push_evaluate,
}:register ()

-- Si le script est chargé alors que la manette/mes nœuds existent déjà
-- (redémarrage de WirePlumber), évalue une fois les objets présents.
Core.timeout_add (500, function ()
  local source = Plugin.find ("standard-event-source")
  if source then
    source:call ("push-event", "gablue-usb-hide/evaluate", nil, nil)
  end
end)
