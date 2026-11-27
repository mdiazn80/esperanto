import { createContext, useContext } from "react";

export type UiLanguage = "en" | "es";

const en = {
  appTagline: "Live transcription & translation",
  start: "Start",
  stop: "Stop",
  loading: "Loading models…",
  listening: "Listening",
  idle: "Stopped",
  translateTo: "Translate to",
  langEn: "English",
  langEs: "Spanish",
  langAuto: "Detect automatically",
  settings: "Settings",
  close: "Close",
  copy: "Copy",
  copied: "Copied",
  export: "Export",
  clear: "Clear",
  clearConfirm: "Clear the whole transcript?",
  emptyTitle: "Nothing transcribed yet",
  emptyBody:
    "Press Start and play a meeting (Teams, Meet, Zoom…) or any audio on your Mac. Only system audio is captured, never the microphone.",
  speakers: "Speakers",
  speakersHint: "Click a name to rename it. Click the label on a line to move it to another speaker.",
  speakerDefault: "Speaker {n}",
  newSpeaker: "New speaker",
  mergeInto: "Merge into…",
  assignTo: "Assign this line to",
  setupTitle: "Before you start",
  permTitle: "System audio recording permission",
  permBody:
    "Esperanto needs the “System Audio Recording Only” permission to hear the audio played by other apps. It does not record your screen or your microphone.",
  permDenied:
    "Permission denied. Enable Esperanto under Privacy & Security → Screen & System Audio Recording → System Audio Recording Only, then press Start again.",
  permRequest: "Request permission",
  permOpen: "Open System Settings",
  modelsMissing: "Download the models needed for the current settings:",
  download: "Download",
  downloading: "Downloading…",
  delete: "Delete",
  installed: "Installed",
  general: "General",
  interfaceLanguage: "Interface language",
  inputLanguage: "Spoken language",
  outputLanguage: "Translation language",
  liveTranslation: "Translate the live line too",
  showTranslation: "Show translation",
  textSize: "Text size",
  appearance: "Appearance",
  themeSystem: "System",
  themeLight: "Light",
  themeDark: "Dark",
  appIcon: "App icon",
  iconAuto: "Match appearance",
  iconHint: "Changes the Dock icon while Esperanto is open.",
  sizeS: "Small",
  sizeM: "Medium",
  sizeL: "Large",
  transcription: "Transcription",
  whisperModel: "Whisper model",
  whisperHint: "Smaller models are faster; larger ones are more accurate. Base is a good balance.",
  pause: "Pause that closes a sentence",
  translation: "Translation",
  translationHint: "Opus-MT models, one per direction.",
  diarization: "Speaker detection",
  diarizationEnable: "Detect different speakers",
  diarizationHint:
    "Voices are told apart by their sound, since meeting apps mix everybody into one stream. It can mix up similar voices at the start: correct it by clicking the speaker label.",
  maxSpeakers: "Maximum speakers",
  similarity: "Voice similarity threshold",
  similarityHint: "Higher creates new speakers more easily.",
  modelsFolder: "Models folder",
  privacy: "Everything runs locally on this Mac. No audio or text leaves your computer.",
  error: "Error",
  errPermission: "Esperanto does not have permission to record system audio yet.",
  errTranslationModel: "Translation model missing: {model}. Download it in Settings.",
  exportTitle: "Export transcript",
  translationPending: "translating…",
} as const;

export type MessageKey = keyof typeof en;

const es: Record<MessageKey, string> = {
  appTagline: "Transcripción y traducción en directo",
  start: "Empezar",
  stop: "Parar",
  loading: "Cargando modelos…",
  listening: "Escuchando",
  idle: "Detenido",
  translateTo: "Traducir a",
  langEn: "Inglés",
  langEs: "Español",
  langAuto: "Detectar automáticamente",
  settings: "Ajustes",
  close: "Cerrar",
  copy: "Copiar",
  copied: "Copiado",
  export: "Exportar",
  clear: "Borrar",
  clearConfirm: "¿Borrar toda la transcripción?",
  emptyTitle: "Aún no hay nada transcrito",
  emptyBody:
    "Pulsa Empezar y reproduce una reunión (Teams, Meet, Zoom…) o cualquier audio en tu Mac. Solo se captura el audio del sistema, nunca el micrófono.",
  speakers: "Hablantes",
  speakersHint:
    "Haz clic en un nombre para cambiarlo. Haz clic en la etiqueta de una línea para asignarla a otro hablante.",
  speakerDefault: "Hablante {n}",
  newSpeaker: "Nuevo hablante",
  mergeInto: "Fusionar con…",
  assignTo: "Asignar esta línea a",
  setupTitle: "Antes de empezar",
  permTitle: "Permiso de grabación del audio del sistema",
  permBody:
    "Esperanto necesita el permiso «Solo grabación de audio del sistema» para oír el audio que reproducen otras apps. No graba tu pantalla ni tu micrófono.",
  permDenied:
    "Permiso denegado. Activa Esperanto en Privacidad y seguridad → Grabación de pantalla y audio del sistema → Solo grabación de audio del sistema, y vuelve a pulsar Empezar.",
  permRequest: "Solicitar permiso",
  permOpen: "Abrir Ajustes del Sistema",
  modelsMissing: "Descarga los modelos necesarios para la configuración actual:",
  download: "Descargar",
  downloading: "Descargando…",
  delete: "Eliminar",
  installed: "Instalado",
  general: "General",
  interfaceLanguage: "Idioma de la interfaz",
  inputLanguage: "Idioma hablado",
  outputLanguage: "Idioma de traducción",
  liveTranslation: "Traducir también la línea en directo",
  showTranslation: "Mostrar traducción",
  textSize: "Tamaño del texto",
  appearance: "Apariencia",
  themeSystem: "Sistema",
  themeLight: "Claro",
  themeDark: "Oscuro",
  appIcon: "Icono de la app",
  iconAuto: "Según la apariencia",
  iconHint: "Cambia el icono del Dock mientras Esperanto está abierto.",
  sizeS: "Pequeño",
  sizeM: "Mediano",
  sizeL: "Grande",
  transcription: "Transcripción",
  whisperModel: "Modelo Whisper",
  whisperHint: "Los modelos pequeños son más rápidos; los grandes, más precisos. Base es un buen equilibrio.",
  pause: "Pausa que cierra una frase",
  translation: "Traducción",
  translationHint: "Modelos Opus-MT, uno por sentido.",
  diarization: "Detección de hablantes",
  diarizationEnable: "Detectar distintos hablantes",
  diarizationHint:
    "Las voces se distinguen por cómo suenan, porque las apps de reuniones mezclan a todos en un solo canal. Al principio puede confundir voces parecidas: corrígelo haciendo clic en la etiqueta del hablante.",
  maxSpeakers: "Máximo de hablantes",
  similarity: "Umbral de similitud de voz",
  similarityHint: "Más alto crea nuevos hablantes con más facilidad.",
  modelsFolder: "Carpeta de modelos",
  privacy: "Todo se ejecuta en local en este Mac. Ni el audio ni el texto salen de tu ordenador.",
  error: "Error",
  errPermission: "Esperanto todavía no tiene permiso para grabar el audio del sistema.",
  errTranslationModel: "Falta el modelo de traducción: {model}. Descárgalo en Ajustes.",
  exportTitle: "Exportar transcripción",
  translationPending: "traduciendo…",
};

export const messages: Record<UiLanguage, Record<MessageKey, string>> = { en, es };

export type Translate = (key: MessageKey, vars?: Record<string, string | number>) => string;

export function makeT(lang: UiLanguage): Translate {
  return (key, vars) => {
    let s = messages[lang][key] ?? messages.en[key];
    if (vars) for (const [k, v] of Object.entries(vars)) s = s.replace(`{${k}}`, String(v));
    return s;
  };
}

export const I18nContext = createContext<Translate>(makeT("en"));
export const useT = () => useContext(I18nContext);
