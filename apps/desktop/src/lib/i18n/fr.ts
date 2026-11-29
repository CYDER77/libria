import type { Messages } from './en'

/** Every user-visible text of the UI, in French. */
export const fr: Messages = {
  model: {
    choose: 'Choisir un modèle…',
    fileFilter: 'Modèles GGUF',
    none: 'Aucun modèle chargé.',
    loading: (file) => `Chargement de ${file}…`,
    loaded: (file) => `Modèle : ${file}`,
  },
  chat: {
    you: 'Vous',
    assistant: 'LibrIA',
    interrupted: '(interrompu)',
    placeholder: 'Écrivez un message…',
    send: 'Envoyer',
    stop: 'Arrêter',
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
    engine_failure: 'Le moteur d’inférence a échoué. Les détails sont dans les journaux.',
    engine_stopped: 'Le moteur d’inférence s’est arrêté. Redémarrez LibrIA.',
    internal: 'Une erreur inattendue s’est produite.',
  },
}
