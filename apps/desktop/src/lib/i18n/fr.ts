import type { Messages } from './en'

/** Every user-visible text of the UI, in French. */
export const fr: Messages = {
  app: {
    name: 'LibrIA',
  },
  language: {
    label: 'Langue',
  },
  model: {
    choose: 'Choisir un fichier .gguf…',
    change: 'Changer de modèle',
    fileFilter: 'Modèles GGUF',
    emptyTitle: 'Choisissez un modèle pour commencer',
    emptyBody:
      'LibrIA fonctionne entièrement sur votre ordinateur. Choisissez un modèle de conversation (instruct) au format GGUF.',
    loading: (file) => `Chargement de ${file}…`,
    ready: 'Le modèle est prêt. Écrivez votre premier message.',
    none: 'Aucun modèle chargé',
  },
  chat: {
    conversation: 'Conversation',
    you: 'Vous',
    assistant: 'LibrIA',
    writing: 'LibrIA écrit…',
    interrupted: 'Interrompu avant la fin',
    message: 'Message',
    placeholder: 'Écrivez un message…',
    placeholderNoModel: 'Choisissez un modèle pour commencer à écrire',
    hint: 'Entrée pour envoyer · Maj+Entrée pour aller à la ligne',
    hintGenerating: 'Échap pour arrêter',
    send: 'Envoyer',
    stop: 'Arrêter',
  },
  code: {
    copy: 'Copier',
    copied: 'Copié',
    copyFailed: 'Copie impossible',
  },
  common: {
    dismiss: 'Fermer',
  },
  errors: {
    empty_message: 'Écrivez quelque chose avant d’envoyer.',
    invalid_model_path: 'Ce chemin ne désigne pas un fichier de modèle.',
    model_not_found: 'Le fichier du modèle est introuvable ou illisible.',
    unsupported_format: 'Ce fichier n’est pas un modèle GGUF.',
    no_model_loaded: 'Choisissez d’abord un modèle.',
    context_too_long: 'La conversation est trop longue pour ce modèle.',
    missing_chat_template:
      'Ce modèle n’a pas de gabarit de conversation (chat template). C’est sans doute un modèle de base : choisissez un modèle « chat » (instruct).',
    unsupported_chat_template: 'Le gabarit de conversation de ce modèle n’est pas pris en charge.',
    empty_reply: 'Le modèle a répondu sans texte.',
    busy: 'Attendez la fin de la tâche en cours.',
    model_in_use: 'Arrêtez ou attendez la fin des réponses en cours avant de changer de modèle.',
    conversation_not_found: 'Cette conversation n’existe plus.',
    storage_failure:
      'Les conversations n’ont pas pu être enregistrées ou lues. Les détails sont dans les journaux.',
    empty_title: 'Donnez un titre à la conversation.',
    title_too_long: 'Ce titre est trop long.',
    engine_failure: 'Le moteur d’inférence a échoué. Les détails sont dans les journaux.',
    engine_stopped: 'Le moteur d’inférence s’est arrêté. Redémarrez LibrIA.',
    internal: 'Une erreur inattendue s’est produite.',
  },
}
